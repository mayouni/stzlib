//! Part B of STRING-SPLIT-01: the find functions of the string group, ported from `engine/src/string/find.zig` and
//! their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for function.
//!
//! Units, as find.zig counts them: every position it answers is a CODEPOINT index counted from 1 (a case-insensitive
//! search of a non-ASCII text answers positions in the case-folded text, as Zig does); `find_first_from` takes its
//! start the same way; `byte_to_cp` takes a BYTE position counted from 1. A case argument of 0 compares without case
//! (ASCII lowering for an ASCII text and needle of up to 512 bytes, Unicode case folding otherwise), anything else
//! compares bytes. -1 answers "not found" and "no string".
//!
//! Zig's search helpers are std.mem's: `index_of_pos`, `last_index_of` and `count` below answer as they do, an empty
//! needle included.

use crate::core::{
    StzFindResult, StzString, bmh_search, bmh_search_ci_ascii, byte_offset_to_codepoint_index, casefold_alloc,
    ci_eql_unicode, ci_match, codepoint_index_to_byte_offset, decode_codepoint, is_all_ascii, str_from, str_new,
    to_external, to_internal, utf8_codepoint_count, utf8_seq_len,
};
use crate::unicode;

/// The longest needle the ASCII case-insensitive path lowers into Zig's stack buffer; a longer one is folded.
const CI_NEEDLE_MAX: usize = 512;

fn lowered(n: &[u8]) -> Vec<u8> {
    n.iter().map(|&b| crate::ascii::lower(b)).collect()
}

/// std.mem.indexOfPos: the first offset at or after `start` where `needle` occurs; `start` itself for an empty one.
fn index_of_pos(hay: &[u8], start: usize, needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    if needle.is_empty() {
        return Some(start);
    }
    let end = hay.len() - needle.len();
    (start..=end).find(|&i| &hay[i..i + needle.len()] == needle)
}

/// std.mem.lastIndexOf for a needle that is not empty.
fn last_index_of(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).rev().find(|&i| &hay[i..i + needle.len()] == needle)
}

fn count_i32(n: usize) -> i32 {
    i32::try_from(n).expect("a count past 2^31")
}

/// Occurrences that do not overlap, counted from the left (std.mem.count); 0 for an empty or longer needle.
fn count_non_overlap_bytes(hay: &[u8], n: &[u8]) -> i32 {
    if n.is_empty() || n.len() > hay.len() {
        return 0;
    }
    if n.len() == 1 {
        return count_i32(hay.iter().filter(|&&b| b == n[0]).count());
    }
    let mut i = 0;
    let mut found = 0;
    while let Some(idx) = index_of_pos(hay, i, n) {
        i = idx + n.len();
        found += 1;
    }
    count_i32(found)
}

// ---- first, last, nth -------------------------------------------------------------------------------------------------

pub fn str_find_first_cs(h: Option<&StzString>, n: &[u8], case: i32) -> i64 {
    if case == 0 {
        return str_find_first_from_cs(h, n, 1, 0);
    }
    let Some(s) = h else { return -1 };
    if n.is_empty() {
        return -1;
    }
    let ascii = s.is_ascii();
    let hay = s.slice();
    if ascii {
        return bmh_search(&hay, n, 0).map_or(-1, to_external);
    }
    let mut from = 0;
    while let Some(pos) = bmh_search(&hay, n, from) {
        if hay[pos] & 0xC0 != 0x80 {
            return to_external(utf8_codepoint_count(&hay[..pos]));
        }
        from = pos + 1;
    }
    -1
}

/// From the codepoint `start_cp` (counted from 1).
pub fn str_find_first_from_cs(h: Option<&StzString>, n: &[u8], start_cp: usize, case: i32) -> i64 {
    let Some(s) = h else { return -1 };
    if n.is_empty() {
        return -1;
    }
    let internal_start = to_internal(i64::try_from(start_cp).expect("a start past the largest i64"));
    if case == 0 {
        let hay = s.slice();
        if is_all_ascii(&hay) && is_all_ascii(n) && n.len() <= CI_NEEDLE_MAX {
            if internal_start > hay.len() {
                return -1;
            }
            return bmh_search_ci_ascii(&hay, &lowered(n), internal_start).map_or(-1, to_external);
        }
        let Some(hay_folded) = casefold_alloc(&hay) else { return -1 };
        let Some(n_folded) = casefold_alloc(n) else { return -1 };
        let mut byte_pos = 0;
        let mut cp_pos = 0;
        while cp_pos < internal_start && byte_pos < hay_folded.len() {
            byte_pos += utf8_seq_len(hay_folded[byte_pos]).unwrap_or(1);
            cp_pos += 1;
        }
        return bmh_search(&hay_folded, &n_folded, byte_pos).map_or(-1, |pos| to_external(byte_offset_to_codepoint_index(&hay_folded, pos)));
    }
    let Some(byte_pos) = s.cp_to_byte_cached(internal_start) else { return -1 };
    let ascii = s.is_ascii();
    let hay = s.slice();
    let mut from = byte_pos;
    while let Some(pos) = bmh_search(&hay, n, from) {
        if hay[pos] & 0xC0 != 0x80 {
            let cp = internal_start + if ascii { pos - byte_pos } else { utf8_codepoint_count(&hay[byte_pos..pos]) };
            return to_external(cp);
        }
        from = pos + 1;
    }
    -1
}

pub fn str_find_last_cs(h: Option<&StzString>, n: &[u8], case: i32) -> i64 {
    let Some(s) = h else { return -1 };
    if n.is_empty() {
        return -1;
    }
    let hay = s.slice();
    if case == 0 {
        let Some(hf) = casefold_alloc(&hay) else { return -1 };
        let Some(nf) = casefold_alloc(n) else { return -1 };
        if nf.len() > hf.len() {
            return -1;
        }
        return last_index_of(&hf, &nf).map_or(-1, |pos| to_external(byte_offset_to_codepoint_index(&hf, pos)));
    }
    last_index_of(&hay, n).map_or(-1, |pos| to_external(byte_offset_to_codepoint_index(&hay, pos)))
}

/// The `n`-th occurrence (from 1), counted one byte past each one found, so occurrences may overlap.
pub fn str_find_nth_cs(h: Option<&StzString>, needle: &[u8], n: i32, case: i32) -> i64 {
    let Some(s) = h else { return -1 };
    if n < 1 {
        return -1;
    }
    let hay = s.slice();
    let (hay_used, ndl_used): (Vec<u8>, Vec<u8>) = if case == 0 {
        let Some(hf) = casefold_alloc(&hay) else { return -1 };
        let Some(nf) = casefold_alloc(needle) else { return -1 };
        (hf, nf)
    } else {
        (hay.to_vec(), needle.to_vec())
    };
    let mut occurrence = 0;
    let mut byte_pos = 0;
    while let Some(pos) = index_of_pos(&hay_used, byte_pos, &ndl_used) {
        occurrence += 1;
        if occurrence == n {
            return to_external(byte_offset_to_codepoint_index(&hay_used, pos));
        }
        byte_pos = pos + 1;
    }
    -1
}

// ---- counts and the find result ----------------------------------------------------------------------------------------

pub fn str_count_of(h: Option<&StzString>, n: &[u8]) -> i32 {
    match h {
        Some(s) if !n.is_empty() => count_non_overlap_bytes(&s.slice(), n),
        _ => 0,
    }
}

pub fn str_count_of_cs(h: Option<&StzString>, n: &[u8], case: i32) -> i32 {
    let Some(s) = h else { return 0 };
    if n.is_empty() {
        return 0;
    }
    if case == 0 {
        let hay = s.slice();
        let Some(hf) = casefold_alloc(&hay) else { return 0 };
        let Some(nf) = casefold_alloc(n) else { return 0 };
        return count_non_overlap_bytes(&hf, &nf);
    }
    str_count_of(h, n)
}

/// Every position of `needle` in `hay`, overlapping (one codepoint on after each), as codepoints from 1.
fn collect_matches(r: &mut StzFindResult, hay: &[u8], needle: &[u8]) {
    if needle.is_empty() || needle.len() > hay.len() {
        return;
    }
    let ascii = is_all_ascii(hay);
    let mut from = 0;
    let mut last_byte = 0;
    let mut cp_at_last = 0;
    while let Some(bpos) = bmh_search(hay, needle, from) {
        let mut cp = bpos;
        if !ascii {
            cp_at_last += utf8_codepoint_count(&hay[last_byte..bpos]);
            last_byte = bpos;
            cp = cp_at_last;
        }
        r.positions.push(to_external(cp));
        from = bpos + utf8_seq_len(hay[bpos]).unwrap_or(1);
    }
}

/// Every position of the needle, overlapping, as codepoints from 1: a find result, empty (never None) for no string
/// or an empty needle.
pub fn str_find_cs(h: Option<&StzString>, s: &[u8], case: i32) -> Option<StzFindResult> {
    let mut r = StzFindResult::new();
    let Some(st) = h else { return Some(r) };
    if s.is_empty() {
        return Some(r);
    }
    let hay = st.slice();
    if case == 0 {
        if is_all_ascii(&hay) && is_all_ascii(s) && s.len() <= CI_NEEDLE_MAX {
            let nb = lowered(s);
            let mut from = 0;
            while let Some(bpos) = bmh_search_ci_ascii(&hay, &nb, from) {
                r.positions.push(to_external(bpos));
                from = bpos + 1;
            }
            return Some(r);
        }
        let Some(hf) = casefold_alloc(&hay) else { return Some(r) };
        let Some(nf) = casefold_alloc(s) else { return Some(r) };
        collect_matches(&mut r, &hf, &nf);
    } else {
        collect_matches(&mut r, &hay, s);
    }
    Some(r)
}

/// Zig's cpEql: two codepoints' bytes equal, or equal once folded when `cs` is 0.
fn cp_eql(a: &[u8], b: &[u8], cs: i32) -> bool {
    if cs != 0 {
        return a == b;
    }
    if a.len() == 1 && b.len() == 1 && a[0] < 128 && b[0] < 128 {
        return crate::ascii::lower(a[0]) == crate::ascii::lower(b[0]);
    }
    ci_eql_unicode(a, b)
}

/// The positions (codepoints from 1) of each codepoint equal to the one before it.
fn find_dupsecutive_chars_cs(h: Option<&StzString>, cs: i32) -> Option<StzFindResult> {
    let mut r = StzFindResult::new();
    let Some(s) = h else { return Some(r) };
    let hay = s.slice();
    let mut byte_pos = 0;
    let mut cp_idx = 0;
    let mut prev: &[u8] = &[];
    while byte_pos < hay.len() {
        let cp_len = utf8_seq_len(hay[byte_pos]).unwrap_or(1);
        let cur = &hay[byte_pos..byte_pos + cp_len];
        if cp_idx >= 1 && cp_eql(cur, prev, cs) {
            r.positions.push(to_external(cp_idx));
        }
        prev = cur;
        byte_pos += cp_len;
        cp_idx += 1;
    }
    Some(r)
}

/// The fold of a window equals the needle's fold (false when either cannot be folded).
fn eql_fold(window: &[u8], need_fold: Option<&[u8]>) -> bool {
    let Some(nf) = need_fold else { return false };
    casefold_alloc(window).is_some_and(|wf| wf == nf)
}

/// The positions (codepoints from 1) where the needle follows itself: the start of each second copy.
fn find_dupsecutive_substring_cs(h: Option<&StzString>, need: &[u8], cs: i32) -> Option<StzFindResult> {
    let mut r = StzFindResult::new();
    let Some(s) = h else { return Some(r) };
    if need.is_empty() {
        return Some(r);
    }
    let src = s.slice();
    let sublen = utf8_codepoint_count(need);
    if sublen == 0 {
        return Some(r);
    }
    let total = utf8_codepoint_count(&src);
    if 2 * sublen > total {
        return Some(r);
    }
    let need_fold = if cs == 0 { casefold_alloc(need) } else { None };
    let mut offs = vec![0usize; total + 1];
    let mut pos = 0;
    let mut k = 0;
    while pos < src.len() && k < total {
        offs[k] = pos;
        pos += utf8_seq_len(src[pos]).unwrap_or(1);
        k += 1;
    }
    offs[total] = src.len();
    let mut i = 0;
    while i + 2 * sublen <= total {
        let first = &src[offs[i]..offs[i + sublen]];
        let second = &src[offs[i + sublen]..offs[i + 2 * sublen]];
        let hit = if cs != 0 {
            first == need && second == need
        } else {
            eql_fold(first, need_fold.as_deref()) && eql_fold(second, need_fold.as_deref())
        };
        if hit {
            r.positions.push(to_external(i + sublen));
            i += sublen;
        } else {
            i += 1;
        }
    }
    Some(r)
}

// ---- tests of a string's start and end ---------------------------------------------------------------------------------

fn flag(b: bool) -> i32 {
    if b { 1 } else { 0 }
}

pub fn str_starts_with_cs(h: Option<&StzString>, prefix: &[u8], case: i32) -> i32 {
    let Some(s) = h else { return 0 };
    if prefix.is_empty() {
        return 1;
    }
    let sl = s.slice();
    if prefix.len() > sl.len() {
        return 0;
    }
    if case == 0 {
        let Some(hp) = casefold_alloc(&sl[..prefix.len()]) else { return 0 };
        let Some(pf) = casefold_alloc(prefix) else { return 0 };
        return flag(hp == pf);
    }
    flag(&sl[..prefix.len()] == prefix)
}

pub fn str_ends_with_cs(h: Option<&StzString>, suffix: &[u8], case: i32) -> i32 {
    let Some(s) = h else { return 0 };
    if suffix.is_empty() {
        return 1;
    }
    let sl = s.slice();
    if suffix.len() > sl.len() {
        return 0;
    }
    let start = sl.len() - suffix.len();
    if case == 0 {
        let Some(hs) = casefold_alloc(&sl[start..]) else { return 0 };
        let Some(sf) = casefold_alloc(suffix) else { return 0 };
        return flag(hs == sf);
    }
    flag(&sl[start..] == suffix)
}

pub fn str_equals_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> i32 {
    match (h1, h2) {
        (Some(a), Some(b)) => {
            let (x, y) = (a.slice(), b.slice());
            if case == 0 { flag(ci_eql_unicode(&x, &y)) } else { flag(*x == *y) }
        }
        _ => 0,
    }
}

/// The first codepoint's value, decoded as Zig decodes it (a bad lead byte is itself).
fn first_cp(bytes: &[u8]) -> i32 {
    let cp_len = utf8_seq_len(bytes[0]).unwrap_or(1);
    decode_codepoint(bytes, 0, cp_len)
}

fn last_cp(bytes: &[u8]) -> i32 {
    let mut i = 0;
    let mut last = 0;
    while i < bytes.len() {
        let cp_len = utf8_seq_len(bytes[i]).unwrap_or(1);
        last = decode_codepoint(bytes, i, cp_len);
        i += cp_len;
    }
    last
}

fn starts_with_kind(h: Option<&StzString>, test: fn(i32) -> i32) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if bytes.is_empty() {
        return 0;
    }
    flag(test(first_cp(&bytes)) != 0)
}

fn ends_with_kind(h: Option<&StzString>, test: fn(i32) -> i32) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if bytes.is_empty() {
        return 0;
    }
    flag(test(last_cp(&bytes)) != 0)
}

/// 1 when the string starts (ends) with one of the '|'-separated texts of `list`; an empty text is skipped.
fn any_affix(h: Option<&StzString>, list: &[u8], case: i32, at_end: bool) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    // the bridge passes the text's length as a c_int (@intCast), as str_starts_with_any_cs takes it
    let _ = i32::try_from(list.len()).expect("a text past 2^31 bytes");
    for part in list.split(|&b| b == b'|') {
        if part.is_empty() || part.len() > src.len() {
            continue;
        }
        let window = if at_end { &src[src.len() - part.len()..] } else { &src[..part.len()] };
        let hit = if case != 0 { window == part } else { ci_match(window, part) };
        if hit {
            return 1;
        }
    }
    0
}

// ---- the bridges of part B (seam.decl's find:: names) ------------------------------------------------------------------

pub fn string_find_first(h: Option<&StzString>, s: &[u8]) -> i64 {
    str_find_first_cs(h, s, 1)
}

pub fn string_find_first_from(h: Option<&StzString>, s: &[u8], start: usize) -> i64 {
    str_find_first_from_cs(h, s, start, 1)
}

/// The codepoint index (from 1) of the codepoint that starts at the BYTE position `pos` (from 1); -1 when none does.
pub fn string_byte_to_cp(h: Option<&StzString>, pos: usize) -> i64 {
    match h {
        Some(s) => i64::from(unicode::byte_to_cp(&s.slice(), i32::try_from(pos).expect("a byte position past 2^31"))),
        None => -1,
    }
}

pub fn string_count_of(h: Option<&StzString>, s: &[u8]) -> i32 {
    str_count_of(h, s)
}

pub fn string_find_dup_secutive_chars(h: Option<&StzString>, cs: i32) -> Option<StzFindResult> {
    find_dupsecutive_chars_cs(h, cs)
}

pub fn string_find_dup_secutive_sub_string(h: Option<&StzString>, s: &[u8], cs: i32) -> Option<StzFindResult> {
    find_dupsecutive_substring_cs(h, s, cs)
}

pub fn string_find_last(h: Option<&StzString>, s: &[u8]) -> i64 {
    str_find_last_cs(h, s, 1)
}

pub fn string_contains(h: Option<&StzString>, s: &[u8]) -> i32 {
    string_contains_cs(h, s, 1)
}

pub fn string_starts_with(h: Option<&StzString>, s: &[u8]) -> i32 {
    str_starts_with_cs(h, s, 1)
}

pub fn string_ends_with(h: Option<&StzString>, s: &[u8]) -> i32 {
    str_ends_with_cs(h, s, 1)
}

pub fn string_find(h: Option<&StzString>, s: &[u8]) -> Option<StzFindResult> {
    str_find_cs(h, s, 1)
}

pub fn string_equals(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    str_equals_cs(h1, h2, 1)
}

pub fn string_find_nth(h: Option<&StzString>, s: &[u8], n: i32) -> i64 {
    str_find_nth_cs(h, s, n, 1)
}

pub fn string_starts_with_letter(h: Option<&StzString>) -> i32 {
    starts_with_kind(h, unicode::is_letter)
}

pub fn string_starts_with_digit(h: Option<&StzString>) -> i32 {
    starts_with_kind(h, unicode::is_digit)
}

pub fn string_ends_with_letter(h: Option<&StzString>) -> i32 {
    ends_with_kind(h, unicode::is_letter)
}

pub fn string_ends_with_digit(h: Option<&StzString>) -> i32 {
    ends_with_kind(h, unicode::is_digit)
}

/// Every position (codepoints from 1) of the codepoint `cp`; an empty result for a value that is no codepoint, None
/// for no string.
pub fn string_find_char(h: Option<&StzString>, cp: u32) -> Option<StzFindResult> {
    let s = h?;
    let mut fr = StzFindResult::new();
    let Some(c) = char::from_u32(cp) else { return Some(fr) };
    let mut enc = [0u8; 4];
    let e = c.encode_utf8(&mut enc).as_bytes();
    collect_matches(&mut fr, &s.slice(), e);
    Some(fr)
}

/// Every substring (of 1 codepoint or more) that occurs more than once, each once, in the order its second
/// occurrence is met, joined by NUL bytes; an empty string for no string or fewer than 2 codepoints.
pub fn string_duplicate_substrings_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let buf = s.slice();
    if buf.is_empty() {
        return str_new();
    }
    let n = utf8_codepoint_count(&buf);
    if n < 2 {
        return str_new();
    }
    let mut cp_offsets = Vec::new();
    let mut off = 0;
    while off < buf.len() {
        cp_offsets.push(off);
        off += utf8_seq_len(buf[off]).unwrap_or(1);
    }
    cp_offsets.push(buf.len());
    let mut seen: std::collections::HashMap<Vec<u8>, u8> = std::collections::HashMap::new();
    let mut out = Vec::new();
    let mut first = true;
    for i in 0..n {
        for j in i + 1..=n {
            let substr = &buf[cp_offsets[i]..cp_offsets[j]];
            let key = if case == 0 {
                match casefold_alloc(substr) {
                    Some(k) => k,
                    None => continue,
                }
            } else {
                substr.to_vec()
            };
            match seen.get_mut(&key) {
                Some(v) => {
                    if *v == 0 {
                        *v = 1;
                        if !first {
                            out.push(0);
                        }
                        out.extend_from_slice(substr);
                        first = false;
                    }
                }
                None => {
                    seen.insert(key, 0);
                }
            }
        }
    }
    Some(StzString::from_vec(out))
}

pub fn string_starts_with_any(h: Option<&StzString>, list: &[u8]) -> i32 {
    any_affix(h, list, 1, false)
}

pub fn string_ends_with_any(h: Option<&StzString>, list: &[u8]) -> i32 {
    any_affix(h, list, 1, true)
}

/// The text between the first `open` and the first `close` after it (bytes; a case-insensitive search finds the
/// positions in the folded text and cuts the original there, as Zig does); an empty string when either is missing,
/// None for no string.
pub fn string_between_first_cs(h: Option<&StzString>, open: &[u8], close: &[u8], cs: i32) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if buf.is_empty() || open.is_empty() || close.is_empty() {
        return str_new();
    }
    let start_pos = if cs != 0 {
        match bmh_search(&buf, open, 0) {
            Some(p) => p,
            None => return str_new(),
        }
    } else {
        let folded_buf = casefold_alloc(&buf)?;
        let folded_needle = casefold_alloc(open)?;
        match bmh_search(&folded_buf, &folded_needle, 0) {
            Some(p) => p,
            None => return str_new(),
        }
    };
    let after_start = start_pos + open.len();
    if after_start >= buf.len() {
        return str_new();
    }
    let remaining = &buf[after_start..];
    let end_pos = if cs != 0 {
        match bmh_search(remaining, close, 0) {
            Some(p) => p,
            None => return str_new(),
        }
    } else {
        let folded_rem = casefold_alloc(remaining)?;
        let folded_end = casefold_alloc(close)?;
        match bmh_search(&folded_rem, &folded_end, 0) {
            Some(p) => p,
            None => return str_new(),
        }
    };
    str_from(&remaining[..end_pos])
}

pub fn string_find_first_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i64 {
    str_find_first_cs(h, s, case)
}

pub fn string_find_first_from_cs(h: Option<&StzString>, s: &[u8], start: usize, case: i32) -> i64 {
    str_find_first_from_cs(h, s, start, case)
}

pub fn string_find_cs(h: Option<&StzString>, s: &[u8], case: i32) -> Option<StzFindResult> {
    str_find_cs(h, s, case)
}

pub fn string_find_last_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i64 {
    str_find_last_cs(h, s, case)
}

pub fn string_count_of_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    str_count_of_cs(h, s, case)
}

pub fn string_contains_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    flag(str_find_first_cs(h, s, case) >= 0)
}

pub fn string_starts_with_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    str_starts_with_cs(h, s, case)
}

pub fn string_ends_with_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    str_ends_with_cs(h, s, case)
}

pub fn string_equals_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> i32 {
    str_equals_cs(h1, h2, case)
}

pub fn string_find_nth_cs(h: Option<&StzString>, s: &[u8], n: i32, case: i32) -> i64 {
    str_find_nth_cs(h, s, n, case)
}

pub fn string_starts_with_any_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    any_affix(h, s, case, false)
}

pub fn string_ends_with_any_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    any_affix(h, s, case, true)
}

/// The codepoints from `start_cp` to `end_cp`, both counted from 1 and both included; an empty string when either is
/// past the end or they are reversed, None for no string.
pub fn string_section_cp(h: Option<&StzString>, start_cp: i64, end_cp: i64) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if buf.is_empty() {
        return str_new();
    }
    let n = utf8_codepoint_count(&buf);
    let s0 = to_internal(start_cp);
    let e0 = to_internal(end_cp);
    if s0 >= n || e0 >= n || s0 > e0 {
        return str_new();
    }
    let byte_start = codepoint_index_to_byte_offset(&buf, s0);
    let byte_end = if e0 + 1 >= n { buf.len() } else { codepoint_index_to_byte_offset(&buf, e0 + 1) };
    str_from(&buf[byte_start..byte_end])
}
