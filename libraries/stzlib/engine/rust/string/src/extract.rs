//! Part D of STRING-SPLIT-01: the extract functions of the string group, ported from `engine/src/string/extract.zig`
//! and their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for function.
//!
//! Units, as the Zig counts them: `string_mid`, `string_left`, `string_right` and every `between` function work in
//! BYTES (`string_mid`'s start from 0); the `_cp` functions, `char_at`, `nth_char`, `slice`, `substring`,
//! `chars_between`, `char_at_to_string` and the substring enumerations in CODEPOINTS, positions from 1;
//! `between_nth` counts occurrences from 0.
//!
//! A new string is made as the Zig makes it: through `str_from` (UTF-8 checked: a cut through a codepoint answers
//! the null handle with the error invalid_utf8) where the Zig calls str_from, and from the bytes as they are where
//! the Zig appends to a new string.
//!
//! Differences from the Zig, each in part D's report:
//! * the codepoint offset table (cpOffsets) is filled to its end: on bytes that are not UTF-8 the Zig's walk can stop
//!   short and leave entries it then reads unset;
//! * `string_substring` with `to` past the last codepoint answers the null handle when `from` is not 1, as its other
//!   out-of-range cases do; the Zig stops the host there (it reads one byte past the string when `to` is one past the
//!   last codepoint, and slices from `from` to byte 0 when it is further), and answers the empty string when `from`
//!   is 1 and `to` is two or more past the end, which is kept;
//! * `string_mid`'s end is computed without overflow (the Zig's start + length overflows on a length near 2^64);
//! * `string_between_cs` (and `string_between_all_cs`) with case 0 matches on the case-folded text and takes each
//!   region from the original at the folded offsets, as the Zig does; where a fold made the text longer and a region
//!   lies past the original's end, the call is refused (the Zig stops the host there);
//! * `string_chars_between` compares `to <= from + 1` without overflow (the Zig's c_int addition overflows at 2^31 - 1
//!   and stops the host).

use crate::core::{
    self, StzStrListResult, StzString, casefold_alloc, decode_codepoint, str_from, str_new, to_internal, utf8_codepoint_count,
    utf8_seq_len,
};
use crate::unicode;
use std::collections::HashSet;

/// cpOffsets: offs[k] is the byte offset of codepoint k, offs[n] the length.
fn cp_offsets(src: &[u8]) -> Vec<usize> {
    let n = utf8_codepoint_count(src);
    let mut offs = vec![src.len(); n + 1];
    let mut pos: usize = 0;
    let mut k: usize = 0;
    while pos < src.len() && k < n {
        offs[k] = pos;
        pos += utf8_seq_len(src[pos]).unwrap_or(1);
        k += 1;
    }
    offs[n] = src.len();
    offs
}

/// The bytes of a list result's source: the substrings computed on them.
fn list_of(h: Option<&StzString>, f: impl FnOnce(&[u8], &mut StzStrListResult)) -> Option<StzStrListResult> {
    let s = h?;
    let src = s.slice();
    let mut r = StzStrListResult::new();
    if !src.is_empty() {
        f(&src, &mut r);
    }
    Some(r)
}

// ---- substring enumeration -----------------------------------------------------------------------------------------------

/// stzenginestringsubstrings: every substring, in (start, end) order, no dedup.
pub fn string_sub_strings(h: Option<&StzString>) -> Option<StzStrListResult> {
    list_of(h, |src, r| {
        let offs = cp_offsets(src);
        let n = offs.len() - 1;
        for i in 0..n {
            for j in i..n {
                r.push(&src[offs[i]..offs[j + 1]]);
            }
        }
    })
}

/// stzenginestringsubstringsuniquecs: the distinct substrings, first-seen order; cs 0 compares them case-folded (a
/// substring that does not fold is left out, as the Zig leaves it).
pub fn string_sub_strings_unique(h: Option<&StzString>, cs: i32) -> Option<StzStrListResult> {
    list_of(h, |src, r| {
        let offs = cp_offsets(src);
        let n = offs.len() - 1;
        let mut seen: HashSet<Vec<u8>> = HashSet::new();
        for i in 0..n {
            for j in i..n {
                let sub = &src[offs[i]..offs[j + 1]];
                let key = if cs != 0 {
                    sub.to_vec()
                } else {
                    match casefold_alloc(sub) {
                        Some(k) => k,
                        None => continue,
                    }
                };
                if !seen.insert(key) {
                    continue;
                }
                r.push(sub);
            }
        }
    })
}

/// stzenginestringconsecutivesubstringsofn: windows of exactly n codepoints, phase-major.
pub fn string_consecutive_sub_strings_of_n(h: Option<&StzString>, n_want: i32) -> Option<StzStrListResult> {
    list_of(h, |src, r| {
        if n_want <= 0 {
            return;
        }
        let offs = cp_offsets(src);
        let total = offs.len() - 1;
        let win = usize::try_from(n_want).unwrap_or(usize::MAX);
        if win > total {
            return;
        }
        for phase in 0..win {
            let mut j = phase;
            while j + win <= total {
                r.push(&src[offs[j]..offs[j + win]]);
                j += win;
            }
        }
    })
}

/// stzenginestringconsecutivesubstrings: for every window 1 .. total/2, the phase-major tiling.
pub fn string_consecutive_sub_strings(h: Option<&StzString>) -> Option<StzStrListResult> {
    list_of(h, |src, r| {
        let offs = cp_offsets(src);
        let total = offs.len() - 1;
        if total <= 1 {
            return;
        }
        for win in 1..=total / 2 {
            for phase in 0..win {
                let mut j = phase;
                while j + win <= total {
                    r.push(&src[offs[j]..offs[j + win]]);
                    j += win;
                }
            }
        }
    })
}

/// stzenginestringwindowsuptohalf: every sliding window of 1 .. total/2 codepoints, length-major, step 1.
pub fn string_windows_upto_half(h: Option<&StzString>) -> Option<StzStrListResult> {
    list_of(h, |src, r| {
        let offs = cp_offsets(src);
        let total = offs.len() - 1;
        if total <= 1 {
            return;
        }
        for win in 1..=total / 2 {
            let mut start = 0;
            while start + win <= total {
                r.push(&src[offs[start]..offs[start + win]]);
                start += 1;
            }
        }
    })
}

/// The non-overlapping occurrences of `needle` in `hay` (a hit advances by the needle's length).
fn count_non_overlapping(hay: &[u8], needle: &[u8]) -> i64 {
    if needle.is_empty() || needle.len() > hay.len() {
        return 0;
    }
    let mut count: i64 = 0;
    let mut pos: usize = 0;
    while pos + needle.len() <= hay.len() {
        if &hay[pos..pos + needle.len()] == needle {
            count += 1;
            pos += needle.len();
        } else {
            pos += 1;
        }
    }
    count
}

/// stzenginestringsubstringsbycountcs: the distinct substrings whose case-sensitive non-overlapping count is n
/// (exact) or at least n; cs sets the dedup only.
pub fn string_sub_strings_by_count(h: Option<&StzString>, n_want: i32, exact: i32, cs: i32) -> Option<StzStrListResult> {
    list_of(h, |src, r| {
        let offs = cp_offsets(src);
        let n = offs.len() - 1;
        let want = i64::from(n_want);
        let mut seen: HashSet<Vec<u8>> = HashSet::new();
        for i in 0..n {
            for j in i..n {
                let sub = &src[offs[i]..offs[j + 1]];
                let key = if cs != 0 {
                    sub.to_vec()
                } else {
                    match casefold_alloc(sub) {
                        Some(k) => k,
                        None => continue,
                    }
                };
                if !seen.insert(key) {
                    continue;
                }
                let cnt = count_non_overlapping(src, sub);
                let matched = if exact != 0 { cnt == want } else { cnt >= want };
                if matched {
                    r.push(sub);
                }
            }
        }
    })
}

// ---- bytes ---------------------------------------------------------------------------------------------------------------

/// stzenginestringmid: `length` bytes from byte `start` (from 0); empty from past the end.
pub fn string_mid(h: Option<&StzString>, start: usize, length: usize) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let sl = s.slice();
    if start >= sl.len() {
        return str_new();
    }
    let end = start.saturating_add(length).min(sl.len());
    str_from(&sl[start..end])
}

/// stzenginestringleft: the first `length` bytes.
pub fn string_left(h: Option<&StzString>, length: usize) -> Option<StzString> {
    string_mid(h, 0, length)
}

/// stzenginestringright: the last `length` bytes.
pub fn string_right(h: Option<&StzString>, length: usize) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let sl = s.slice();
    if length >= sl.len() {
        return str_from(&sl);
    }
    str_from(&sl[sl.len() - length..])
}

/// stzenginestringtrimmed: white space (Unicode) taken from both ends.
pub fn string_trimmed(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let mut start: usize = 0;
    while start < bytes.len() {
        let cp_len = utf8_seq_len(bytes[start]).unwrap_or(1);
        let cp = decode_codepoint(&bytes, start, cp_len);
        if unicode::is_space(cp) == 0 {
            break;
        }
        start += cp_len;
    }
    let mut end = bytes.len();
    while end > start {
        let mut back = end - 1;
        while back > start && (bytes[back] & 0xC0) == 0x80 {
            back -= 1;
        }
        let cp_len = utf8_seq_len(bytes[back]).unwrap_or(1);
        let cp = decode_codepoint(&bytes, back, cp_len);
        if unicode::is_space(cp) == 0 {
            break;
        }
        end = back;
    }
    // a run of white space can end inside a cut codepoint: the slice is checked as the Zig's str_from checks it
    str_from(&bytes[start..end.max(start)])
}

// ---- codepoints ----------------------------------------------------------------------------------------------------------

/// A usize position from the bridge as the i64 toInternal takes (the Zig's @intCast stops past i64).
fn pos_i64(p: usize) -> i64 {
    i64::try_from(p).unwrap_or(i64::MAX)
}

/// stzenginestringnthchar: the codepoint at position `cp_index` (from 1); empty past the end.
pub fn string_nth_char(h: Option<&StzString>, cp_index: usize) -> Option<StzString> {
    if let Some(s) = h {
        let hay = s.slice();
        let internal = to_internal(pos_i64(cp_index));
        let mut byte_pos: usize = 0;
        let mut cp: usize = 0;
        while byte_pos < hay.len() && cp < internal {
            byte_pos += utf8_seq_len(hay[byte_pos]).unwrap_or(1);
            cp += 1;
        }
        if byte_pos < hay.len() {
            let cp_len = utf8_seq_len(hay[byte_pos]).unwrap_or(1);
            let end = (byte_pos + cp_len).min(hay.len());
            return str_from(&hay[byte_pos..end]);
        }
    }
    str_new()
}

/// stzenginestringslice: `cp_count` codepoints from position `start_cp` (from 1).
pub fn string_slice(h: Option<&StzString>, start_cp: usize, cp_count: usize) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let hay = s.slice();
    let internal = to_internal(pos_i64(start_cp));
    let mut byte_pos: usize = 0;
    let mut cp: usize = 0;
    while byte_pos < hay.len() && cp < internal {
        byte_pos += utf8_seq_len(hay[byte_pos]).unwrap_or(1);
        cp += 1;
    }
    let byte_start = byte_pos.min(hay.len());
    let mut count: usize = 0;
    while byte_pos < hay.len() && count < cp_count {
        byte_pos += utf8_seq_len(hay[byte_pos]).unwrap_or(1);
        count += 1;
    }
    let end = byte_pos.min(hay.len());
    str_from(&hay[byte_start..end])
}

/// fold for matching only: simple lower case, and Greek final sigma onto sigma.
fn fold_cp(cp: i32) -> i32 {
    let f = unicode::to_lower(cp);
    if f == 0x03C2 { 0x03C3 } else { f }
}

/// Does `needle` sit at byte `pos` of `hay`, ignoring case? The number of HAYSTACK bytes it spans.
fn ci_match_at(hay: &[u8], pos: usize, needle: &[u8]) -> Option<usize> {
    let mut hay_at = pos;
    let mut needle_at: usize = 0;
    while needle_at < needle.len() {
        if hay_at >= hay.len() {
            return None;
        }
        let hay_cp_len = utf8_seq_len(hay[hay_at]).unwrap_or(1);
        let needle_cp_len = utf8_seq_len(needle[needle_at]).unwrap_or(1);
        if hay_at + hay_cp_len > hay.len() || needle_at + needle_cp_len > needle.len() {
            return None;
        }
        if fold_cp(decode_codepoint(hay, hay_at, hay_cp_len)) != fold_cp(decode_codepoint(needle, needle_at, needle_cp_len)) {
            return None;
        }
        hay_at += hay_cp_len;
        needle_at += needle_cp_len;
    }
    Some(hay_at - pos)
}

/// The first case-insensitive occurrence of `needle` at or after `from`, as original byte offsets.
fn ci_find(hay: &[u8], from: usize, needle: &[u8]) -> Option<(usize, usize)> {
    let mut i = from;
    while i < hay.len() {
        if let Some(span) = ci_match_at(hay, i, needle) {
            return Some((i, i + span));
        }
        i += utf8_seq_len(hay[i]).unwrap_or(1);
    }
    None
}

/// `str_bounded_by_cs`, which the list native stzenginestringboundedbylist calls: every region between `op` and
/// `cl`, in one forward pass, a NUL after EVERY item. The same bound on both sides overlaps (the closer opens the
/// next region); distinct bounds resume after the closer. case 0 folds one codepoint at a time against the original
/// bytes.
pub fn str_bounded_by_cs(h: Option<&StzString>, op: &[u8], cl: &[u8], case: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    if op.is_empty() || cl.is_empty() {
        return str_new();
    }
    let hay = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let same_bounds = op == cl;
    let sensitive = case != 0;
    let mut pos: usize = 0;
    loop {
        let open_end = if sensitive {
            let Some(at) = find_at(&hay, pos, op) else { break };
            at + op.len()
        } else {
            let Some((_, end)) = ci_find(&hay, pos, op) else { break };
            end
        };
        if open_end > hay.len() {
            break;
        }
        let (close_at, close_end) = if sensitive {
            let Some(at) = find_at(&hay, open_end, cl) else { break };
            (at, at + cl.len())
        } else {
            let Some(m) = ci_find(&hay, open_end, cl) else { break };
            m
        };
        out.extend_from_slice(&hay[open_end..close_at]);
        out.push(0);
        pos = if same_bounds { close_at } else { close_end };
    }
    Some(StzString::from_vec(out))
}

/// std.mem.indexOfPos: the first `needle` (not empty) at or after `from`.
fn find_at(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || from > hay.len() || needle.len() > hay.len() - from {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

/// stzenginestringcharat: the codepoint at position `idx` (from 1); -1 past the end.
pub fn string_char_at(h: Option<&StzString>, idx: i32) -> i32 {
    let Some(s) = h else { return -1 };
    let internal = to_internal(i64::from(idx));
    let Some(byte_off) = s.cp_to_byte_cached(internal) else { return -1 };
    unicode::iterate(&s.slice(), byte_off)
}

/// stzenginestringmidcp: `count` codepoints from position `start` (from 1).
pub fn string_mid_cp(h: Option<&StzString>, start: i32, count: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let internal_start = to_internal(i64::from(start));
    let count = if count > 0 { usize::try_from(count).unwrap_or(0) } else { 0 };
    let Some(byte_start) = s.cp_to_byte_cached(internal_start) else { return str_new() };
    let len = s.size();
    let byte_end = s.cp_to_byte_cached(internal_start + count).unwrap_or(len);
    let src = s.slice();
    str_from(&src[byte_start..byte_end.max(byte_start)])
}

/// stzenginestringleftcp: the first `count` codepoints.
pub fn string_left_cp(h: Option<&StzString>, count: i32) -> Option<StzString> {
    string_mid_cp(h, 1, count)
}

/// stzenginestringrightcp: the last `count` codepoints.
pub fn string_right_cp(h: Option<&StzString>, count: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let total = utf8_codepoint_count(&s.slice());
    let back = usize::try_from(count.max(0)).unwrap_or(0);
    let start_cp = i32::try_from(total.saturating_sub(back)).unwrap_or(i32::MAX);
    string_mid_cp(h, start_cp.saturating_add(1), count)
}

/// stzenginestringgraphemecount: the extended grapheme clusters.
pub fn string_grapheme_count(h: Option<&StzString>) -> i32 {
    h.map_or(0, |s| unicode::grapheme_count(&s.slice()))
}

/// stzenginestringnormalize: NFC 0, NFD 1, NFKC 2, NFKD 3; empty for another form or an empty text.
pub fn string_normalize(h: Option<&StzString>, form: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    match unicode::normalize(&s.slice(), form) {
        Some(v) if !v.is_empty() => str_from(&v),
        _ => str_new(),
    }
}

/// stzenginestringstripmarks: the text without its combining marks.
pub fn string_strip_marks(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    match unicode::strip_marks(&s.slice()) {
        Some(v) if !v.is_empty() => str_from(&v),
        _ => str_new(),
    }
}

// ---- between delimiters (bytes) ------------------------------------------------------------------------------------------
// The base verb is ALL matches: the regions NUL-delimited (a NUL between two, none after the last).

/// The regions between `open` and `close` of `src`, compared through `key` (the bytes themselves, or their fold),
/// each region taken from `src` at the key's offsets.
fn between_in(src: &[u8], key_src: &[u8], open: &[u8], close: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut i: usize = 0;
    let mut found_any = false;
    'outer: while i + open.len() <= key_src.len() {
        if &key_src[i..i + open.len()] == open {
            let after_open = i + open.len();
            let mut j = after_open;
            loop {
                if j + close.len() > key_src.len() {
                    break 'outer;
                }
                if &key_src[j..j + close.len()] == close {
                    if found_any {
                        out.push(0);
                    }
                    // a fold of another length leaves these offsets off the original bytes: the Zig slices the
                    // original with them anyway, and stops the host past its end; here the call is refused there
                    let Some(region) = src.get(after_open..j) else {
                        panic!("a case fold made the text longer, and a region found in the fold lies past the end of the text");
                    };
                    out.extend_from_slice(region);
                    found_any = true;
                    i = j + close.len();
                    continue 'outer;
                }
                j += 1;
            }
        }
        i += 1;
    }
    out
}

/// stzenginestringbetween: every region between `open` and `close`, NUL-delimited.
pub fn string_between(h: Option<&StzString>, open: &[u8], close: &[u8]) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() || open.is_empty() || close.is_empty() {
        return str_new();
    }
    Some(StzString::from_vec(between_in(&src, &src, open, close)))
}

/// stzenginestringbetweencs: the same; case 0 matches on the case-folded text and takes the regions from the
/// original at the folded offsets (as the Zig does).
pub fn string_between_cs(h: Option<&StzString>, open: &[u8], close: &[u8], cs: i32) -> Option<StzString> {
    if cs != 0 {
        return string_between(h, open, close);
    }
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() || open.is_empty() || close.is_empty() {
        return str_new();
    }
    let folded_open = casefold_alloc(open)?;
    let folded_close = casefold_alloc(close)?;
    let folded_src = casefold_alloc(&src)?;
    Some(StzString::from_vec(between_in(&src, &folded_src, &folded_open, &folded_close)))
}

/// stzenginestringbetweenall: the Zig's alias of string_between.
pub fn string_between_all(h: Option<&StzString>, open: &[u8], close: &[u8]) -> Option<StzString> {
    string_between(h, open, close)
}

/// stzenginestringbetweenallcs: the Zig's alias of string_between_cs.
pub fn string_between_all_cs(h: Option<&StzString>, open: &[u8], close: &[u8], cs: i32) -> Option<StzString> {
    string_between_cs(h, open, close, cs)
}

/// stzenginestringbetweennth: the region after the `nth` opener (from 0); the null handle when there is none.
pub fn string_between_nth(h: Option<&StzString>, open: &[u8], close: &[u8], nth: i32) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    if open.is_empty() || close.is_empty() {
        return None;
    }
    let mut occurrence: i32 = 0;
    let mut i: usize = 0;
    while i + open.len() <= bytes.len() {
        if &bytes[i..i + open.len()] == open {
            if occurrence == nth {
                let after_open = i + open.len();
                let mut j = after_open;
                while j + close.len() <= bytes.len() {
                    if &bytes[j..j + close.len()] == close {
                        return str_from(&bytes[after_open..j]);
                    }
                    j += 1;
                }
                return None;
            }
            occurrence += 1;
            i += open.len();
        } else {
            i += 1;
        }
    }
    None
}

/// stzenginestringbetweenlast: the last region; the null handle when there is none.
pub fn string_between_last(h: Option<&StzString>, open: &[u8], close: &[u8]) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    if open.is_empty() || close.is_empty() {
        return None;
    }
    let mut last: Option<(usize, usize)> = None;
    let mut i: usize = 0;
    'outer: while i + open.len() <= bytes.len() {
        if &bytes[i..i + open.len()] == open {
            let after_open = i + open.len();
            let mut j = after_open;
            loop {
                if j + close.len() > bytes.len() {
                    break 'outer;
                }
                if &bytes[j..j + close.len()] == close {
                    last = Some((after_open, j));
                    i = j + close.len();
                    continue 'outer;
                }
                j += 1;
            }
        }
        i += 1;
    }
    let (ls, le) = last?;
    str_from(&bytes[ls..le])
}

/// stzenginestringcountbetween: the number of regions.
pub fn string_count_between(h: Option<&StzString>, open: &[u8], close: &[u8]) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if open.is_empty() || close.is_empty() {
        return 0;
    }
    let mut count: i32 = 0;
    let mut i: usize = 0;
    'outer: while i + open.len() <= bytes.len() {
        if &bytes[i..i + open.len()] == open {
            let after_open = i + open.len();
            let mut j = after_open;
            loop {
                if j + close.len() > bytes.len() {
                    break 'outer;
                }
                if &bytes[j..j + close.len()] == close {
                    count += 1;
                    i = j + close.len();
                    continue 'outer;
                }
                j += 1;
            }
        }
        i += 1;
    }
    count
}

/// stzenginestringbetweenfirst: the first region; empty when there is none.
pub fn string_between_first(h: Option<&StzString>, open: &[u8], close: &[u8]) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if open.is_empty() || close.is_empty() {
        return str_new();
    }
    let mut i: usize = 0;
    while i + open.len() <= src.len() {
        if &src[i..i + open.len()] == open {
            let start = i + open.len();
            let mut j = start;
            while j + close.len() <= src.len() {
                if &src[j..j + close.len()] == close {
                    return Some(StzString::from_vec(src[start..j].to_vec()));
                }
                j += 1;
            }
            return str_new();
        }
        i += 1;
    }
    str_new()
}

// ---- substring, chars between, char at -----------------------------------------------------------------------------------

/// stzenginestringsubstring: codepoints `from` .. `to` (from 1, both included); the null handle out of range.
pub fn string_substring(h: Option<&StzString>, from: i32, to: i32) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if i64::from(from) < core::INDEX_BASE || i64::from(to) < core::INDEX_BASE {
        return None;
    }
    let from = to_internal(i64::from(from));
    let to = to_internal(i64::from(to));
    if to < from {
        return None;
    }
    let mut off: usize = 0;
    let mut cp_i: usize = 0;
    let mut start_byte: usize = 0;
    let mut end_byte: usize = 0;
    let mut found_start = false;
    while off < buf.len() {
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        if cp_i == from {
            start_byte = off;
            found_start = true;
        }
        if cp_i == to {
            end_byte = off + cp_len;
            break;
        }
        off += cp_len;
        cp_i += 1;
    }
    if !found_start {
        return None;
    }
    if end_byte == 0 && cp_i == to {
        // the Zig reads buf[off] here; off can be the length (`to` one past the last codepoint): no such codepoint
        let cp_len = utf8_seq_len(*buf.get(off)?)?;
        end_byte = off + cp_len;
    }
    if end_byte < start_byte || end_byte > buf.len() {
        return None;
    }
    Some(StzString::from_vec(buf[start_byte..end_byte].to_vec()))
}

/// stzenginestringcharsbetween: the codepoints strictly between positions `from` and `to` (from 1).
pub fn string_chars_between(h: Option<&StzString>, from: i32, to: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let (f, t) = (i64::from(from), i64::from(to));
    if f < core::INDEX_BASE || t < core::INDEX_BASE || t <= f + 1 {
        return str_new();
    }
    let from_internal = to_internal(f);
    let to_internal_ = to_internal(t);
    if to_internal_ <= from_internal + 1 {
        return str_new();
    }
    let Some(byte_start) = s.cp_to_byte_cached(from_internal + 1) else { return str_new() };
    let len = s.size();
    let byte_end = s.cp_to_byte_cached(to_internal_).unwrap_or(len);
    if byte_start >= byte_end {
        return str_new();
    }
    let src = s.slice();
    str_from(&src[byte_start..byte_end])
}

/// stzenginestringcharattostring: the codepoint at position `idx` (from 1) as a string; the null handle out of range.
pub fn string_char_at_to_string(h: Option<&StzString>, idx: i32) -> Option<StzString> {
    let s = h?;
    if i64::from(idx) < core::INDEX_BASE {
        return None;
    }
    let off = s.cp_to_byte_cached(to_internal(i64::from(idx)))?;
    let buf = s.slice();
    if off >= buf.len() {
        return None;
    }
    let cp_len = utf8_seq_len(buf[off])?;
    if off + cp_len > buf.len() {
        return None;
    }
    Some(StzString::from_vec(buf[off..off + cp_len].to_vec()))
}

/// stzenginestringcpcount: the number of codepoints.
pub fn string_cp_count(h: Option<&StzString>) -> i32 {
    h.map_or(0, |s| i32::try_from(utf8_codepoint_count(&s.slice())).unwrap_or(i32::MAX))
}
