//! Part C of STRING-SPLIT-01: the replace and remove functions of the string group, ported from
//! `engine/src/string/replace.zig` and their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for
//! function.
//!
//! Units, as replace.zig counts them: needles and replacements are BYTES; a position or a count (`replace_range`,
//! `remove_range`, `remove_char_at`, `replace_char_at`, `replace_substring`, `replace_at`, `insert_cp`) is in
//! CODEPOINTS counted from 1; `replace_nth` counts its occurrence from 1, while `remove_nth` and the `*_nth_between`
//! functions count theirs from 0, as Zig does; a word (`remove_nth_word`, `insert_word_at`, `remove_duplicate_words`)
//! is a run between spaces (and tabs for `remove_duplicate_words`). A case argument of 0 compares without case.
//!
//! `string_replace`, `string_replace_cs` and `string_insert_cp` change the string in place and answer nothing; every
//! other function answers a new string.
//!
//! Differences from the Zig column: `remove_duplicate_words` remembers every word (Zig keeps the first 256 in a fixed
//! array, so a later repeat of a word past them stays); `remove_nth_word` and `insert_word_at` keep every word (Zig
//! reads the first 256 and drops the rest of the text).

use crate::core::{
    StzString, casefold_alloc, ci_match, decode_codepoint, str_from, str_new, to_internal, utf8_codepoint_count, utf8_decode,
    utf8_seq_len, INDEX_BASE,
};
use crate::unicode;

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

fn index_of(hay: &[u8], needle: &[u8]) -> Option<usize> {
    index_of_pos(hay, 0, needle)
}

/// Zig's str_copy: the same bytes, unchecked.
fn copy_of(s: &StzString) -> Option<StzString> {
    Some(StzString::from_vec(s.to_vec()))
}

fn joined(parts: &[&[u8]]) -> Option<StzString> {
    Some(StzString::from_vec(parts.concat()))
}

/// The first case-insensitive match from `start` (each window compared folded); None for an empty needle.
fn find_first_ci_from(hay: &[u8], start: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || start + needle.len() > hay.len() {
        return None;
    }
    (start..=hay.len() - needle.len()).find(|&p| ci_match(&hay[p..p + needle.len()], needle))
}

/// Each codepoint cut by its announced length (one byte for a byte that leads nothing), as Zig walks before a count.
fn skip_cps(src: &[u8], mut byte_pos: usize, count: usize) -> usize {
    let mut n = 0;
    while byte_pos < src.len() && n < count {
        byte_pos += utf8_seq_len(src[byte_pos]).unwrap_or(1);
        n += 1;
    }
    byte_pos
}

/// The codepoints of a charset, cut by their announced length, stopping at a byte that leads nothing or a cut one.
fn in_charset(cp: &[u8], charset: &[u8]) -> bool {
    let mut coff = 0;
    while coff < charset.len() {
        let Some(c_len) = utf8_seq_len(charset[coff]) else { break };
        if coff + c_len > charset.len() {
            break;
        }
        if c_len == cp.len() && &charset[coff..coff + c_len] == cp {
            return true;
        }
        coff += c_len;
    }
    false
}

// ---- in place ----------------------------------------------------------------------------------------------------------

/// Replaces every occurrence of `old` in place. Case 0 matches the folded text and steps the original by `old`'s own
/// length at each match, as Zig does.
pub fn str_replace_cs(h: Option<&StzString>, old: &[u8], new: &[u8], case: i32) {
    let Some(s) = h else { return };
    if old.is_empty() {
        return;
    }
    let src = s.to_vec();
    if case == 0 {
        let Some(src_folded) = casefold_alloc(&src) else { return };
        let Some(old_folded) = casefold_alloc(old) else { return };
        let mut result = Vec::new();
        let mut pos = 0;
        let mut fpos = 0;
        while pos <= src.len() && fpos <= src_folded.len() {
            if fpos + old_folded.len() <= src_folded.len() && src_folded[fpos..fpos + old_folded.len()] == old_folded[..] {
                result.extend_from_slice(new);
                pos += old.len();
                fpos += old_folded.len();
            } else if pos < src.len() {
                let cp_len = utf8_seq_len(src[pos]).unwrap_or(1);
                let fcp_len = if fpos < src_folded.len() { utf8_seq_len(src_folded[fpos]).unwrap_or(1) } else { 1 };
                result.extend_from_slice(&src[pos..(pos + cp_len).min(src.len())]);
                pos += cp_len;
                fpos += fcp_len;
            } else {
                break;
            }
        }
        s.set(result);
        return;
    }
    let mut result = Vec::with_capacity(src.len());
    let mut pos = 0;
    while pos < src.len() {
        match index_of_pos(&src, pos, old) {
            Some(m) => {
                result.extend_from_slice(&src[pos..m]);
                result.extend_from_slice(new);
                pos = m + old.len();
            }
            None => {
                result.extend_from_slice(&src[pos..]);
                break;
            }
        }
    }
    s.set(result);
}

/// Inserts at a CODEPOINT position counted from 1, in place; nothing past the end.
pub fn str_insert_cp(h: Option<&StzString>, cp_pos: i32, utf8: &[u8]) {
    let Some(s) = h else { return };
    if utf8.is_empty() {
        return;
    }
    let internal = to_internal(i64::from(cp_pos));
    let Some(byte_pos) = s.cp_to_byte_cached(internal) else { return };
    s.edit(|d| {
        d.splice(byte_pos..byte_pos, utf8.iter().copied());
    });
}

// ---- first, last, nth --------------------------------------------------------------------------------------------------

fn replace_one_at(hay: &[u8], pos: usize, old_len: usize, replacement: &[u8]) -> Option<StzString> {
    joined(&[&hay[..pos], replacement, &hay[pos + old_len..]])
}

pub fn str_replace_first_cs(h: Option<&StzString>, old: &[u8], new: &[u8], case: i32) -> Option<StzString> {
    let s = h?;
    let hay = s.slice();
    let pos = if case == 0 { find_first_ci_from(&hay, 0, old) } else { index_of(&hay, old) };
    match pos {
        Some(p) => replace_one_at(&hay, p, old.len(), new),
        None => str_from(&hay),
    }
}

pub fn str_replace_last_cs(h: Option<&StzString>, old: &[u8], new: &[u8], case: i32) -> Option<StzString> {
    let s = h?;
    let hay = s.slice();
    let mut last = None;
    let mut from = 0;
    while from <= hay.len() {
        let found = if case == 0 { find_first_ci_from(&hay, from, old) } else { index_of_pos(&hay, from, old) };
        match found {
            Some(p) => {
                last = Some(p);
                from = p + 1;
            }
            None => break,
        }
    }
    match last {
        Some(p) => replace_one_at(&hay, p, old.len(), new),
        None => str_from(&hay),
    }
}

/// The `n`-th occurrence, counted from 1, each search one byte after the last match.
pub fn str_replace_nth_cs(h: Option<&StzString>, old: &[u8], new: &[u8], n: i32, case: i32) -> Option<StzString> {
    let s = h?;
    let hay = s.slice();
    if n < 1 {
        return str_from(&hay);
    }
    let mut occurrence = 0;
    let mut from = 0;
    while from <= hay.len() {
        let found = if case == 0 { find_first_ci_from(&hay, from, old) } else { index_of_pos(&hay, from, old) };
        match found {
            Some(p) => {
                occurrence += 1;
                if occurrence == n {
                    return replace_one_at(&hay, p, old.len(), new);
                }
                from = p + 1;
            }
            None => break,
        }
    }
    str_from(&hay)
}

pub fn str_remove_cs(h: Option<&StzString>, needle: &[u8], case: i32) -> Option<StzString> {
    if case == 0 {
        let s = h?;
        let r = StzString::from_vec(s.to_vec());
        str_replace_cs(Some(&r), needle, b"", 0);
        return Some(r);
    }
    let s = h?;
    let hay = s.slice();
    if needle.is_empty() {
        return str_from(&hay);
    }
    let mut out = Vec::new();
    let mut start = 0;
    while let Some(pos) = index_of_pos(&hay, start, needle) {
        out.extend_from_slice(&hay[start..pos]);
        start = pos + needle.len();
    }
    out.extend_from_slice(&hay[start..]);
    Some(StzString::from_vec(out))
}

/// Codepoints from `start_cp` (counted from 1) for `cp_count`, removed.
fn str_remove_range(h: Option<&StzString>, start_cp: usize, cp_count: usize) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() || cp_count == 0 {
        return str_from(&src);
    }
    let internal_start = to_internal(i64::try_from(start_cp).expect("a position past the largest i64"));
    let remove_start = skip_cps(&src, 0, internal_start);
    let remove_end = skip_cps(&src, remove_start, cp_count);
    joined(&[&src[..remove_start], &src[remove_end..]])
}

// ---- between -----------------------------------------------------------------------------------------------------------

/// Every `open ... close` span (both delimiters included) replaced by `rep`; an `open` with no `close` after it
/// leaves the rest as it is.
fn str_replace_between(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8]) -> Option<StzString> {
    replace_nth_between(h, open, close, rep, None)
}

/// The `nth` span (counted from 0) replaced, or every span for None.
fn replace_nth_between(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8], nth: Option<i32>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() || open.is_empty() || close.is_empty() || nth.is_some_and(|n| n < 0) {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut i = 0;
    let mut occurrence = 0;
    while i < src.len() {
        if i + open.len() <= src.len() && &src[i..i + open.len()] == open {
            let mut j = i + open.len();
            let mut found_close = false;
            while j + close.len() <= src.len() {
                if &src[j..j + close.len()] == close {
                    if nth.is_none_or(|n| occurrence == n) {
                        out.extend_from_slice(rep);
                    } else {
                        out.extend_from_slice(&src[i..j + close.len()]);
                    }
                    occurrence += 1;
                    i = j + close.len();
                    found_close = true;
                    break;
                }
                j += 1;
            }
            if !found_close {
                out.extend_from_slice(&src[i..]);
                return Some(StzString::from_vec(out));
            }
            continue;
        }
        out.push(src[i]);
        i += 1;
    }
    Some(StzString::from_vec(out))
}

fn str_replace_first_between(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8]) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() || open.is_empty() || close.is_empty() {
        return str_from(&src);
    }
    let Some(open_pos) = index_of(&src, open) else { return str_from(&src) };
    let search_start = open_pos + open.len();
    if search_start > src.len() {
        return str_from(&src);
    }
    let Some(close_rel) = index_of(&src[search_start..], close) else { return str_from(&src) };
    let close_end = search_start + close_rel + close.len();
    joined(&[&src[..open_pos], rep, &src[close_end..]])
}

fn str_replace_last_between(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8]) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() || open.is_empty() || close.is_empty() {
        return str_from(&src);
    }
    let mut total = 0;
    let mut ci = 0;
    'scan: while ci < src.len() {
        if ci + open.len() <= src.len() && &src[ci..ci + open.len()] == open {
            let mut cj = ci + open.len();
            while cj + close.len() <= src.len() {
                if &src[cj..cj + close.len()] == close {
                    total += 1;
                    ci = cj + close.len();
                    continue 'scan;
                }
                cj += 1;
            }
            break;
        }
        ci += 1;
    }
    if total == 0 {
        return str_from(&src);
    }
    drop(src);
    replace_nth_between(h, open, close, rep, Some(total - 1))
}

// ---- words -------------------------------------------------------------------------------------------------------------

/// The runs between spaces, as (start, end) byte offsets.
fn space_words(src: &[u8]) -> Vec<(usize, usize)> {
    let mut words = Vec::new();
    let mut i = 0;
    while i < src.len() {
        while i < src.len() && src[i] == b' ' {
            i += 1;
        }
        if i >= src.len() {
            break;
        }
        let start = i;
        while i < src.len() && src[i] != b' ' {
            i += 1;
        }
        words.push((start, i));
    }
    words
}

// ---- the bridges of part C (seam.decl's replace:: names) ---------------------------------------------------------------

/// Each of the NUL-separated `olds` replaced by the NUL-separated `news` at the same place (the empty text past the
/// last), scanning left to right and trying the olds in their order at each byte; case 0 matches without case.
pub fn string_replace_many_cs(h: Option<&StzString>, olds: &[u8], news: &[u8], cs: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if olds.is_empty() {
        return Some(StzString::from_vec(src.to_vec()));
    }
    let split = |buf: &[u8]| -> Vec<Vec<u8>> {
        let mut v: Vec<Vec<u8>> = buf.split(|&b| b == 0).map(<[u8]>::to_vec).collect();
        // splitNulInto keeps a last segment only when it is not empty
        if buf.last() == Some(&0) || buf.is_empty() {
            v.pop();
        }
        v
    };
    let olds_v = split(olds);
    let news_v = if news.is_empty() { Vec::new() } else { split(news) };
    let mut buckets: Vec<Vec<usize>> = vec![Vec::new(); 256];
    for (k, old) in olds_v.iter().enumerate() {
        let Some(&fb) = old.first() else { continue };
        buckets[usize::from(fb)].push(k);
        if cs == 0 {
            let alt = if fb.is_ascii_lowercase() {
                Some(fb - 32)
            } else if fb.is_ascii_uppercase() {
                Some(fb + 32)
            } else {
                None
            };
            if let Some(a) = alt {
                buckets[usize::from(a)].push(k);
            }
        }
    }
    let mut out = Vec::with_capacity(src.len());
    let mut pos = 0;
    'outer: while pos < src.len() {
        for &k in &buckets[usize::from(src[pos])] {
            let old = &olds_v[k];
            if pos + old.len() > src.len() {
                continue;
            }
            let window = &src[pos..pos + old.len()];
            let hit = if cs != 0 { window == old.as_slice() } else { ci_match(window, old) };
            if hit {
                out.extend_from_slice(news_v.get(k).map_or(&[][..], Vec::as_slice));
                pos += old.len();
                continue 'outer;
            }
        }
        out.push(src[pos]);
        pos += 1;
    }
    Some(StzString::from_vec(out))
}

pub fn string_replace(h: Option<&StzString>, old: &[u8], new: &[u8]) {
    str_replace_cs(h, old, new, 1);
}

/// `range` codepoints from `start` (counted from 1) replaced by `s`.
pub fn string_replace_range(h: Option<&StzString>, start: usize, range: usize, s: &[u8]) -> Option<StzString> {
    let st = h?;
    let hay = st.slice();
    if hay.is_empty() {
        return str_from(&hay);
    }
    let internal_start = to_internal(i64::try_from(start).expect("a position past the largest i64"));
    let byte_start = skip_cps(&hay, 0, internal_start);
    let byte_end = skip_cps(&hay, byte_start, range);
    joined(&[&hay[..byte_start], s, &hay[byte_end..]])
}

pub fn string_remove_range(h: Option<&StzString>, start_cp: usize, cp_count: usize) -> Option<StzString> {
    str_remove_range(h, start_cp, cp_count)
}

pub fn string_replace_first(h: Option<&StzString>, old: &[u8], new: &[u8]) -> Option<StzString> {
    str_replace_first_cs(h, old, new, 1)
}

pub fn string_replace_last(h: Option<&StzString>, old: &[u8], new: &[u8]) -> Option<StzString> {
    str_replace_last_cs(h, old, new, 1)
}

pub fn string_replace_nth(h: Option<&StzString>, old: &[u8], new: &[u8], n: i32) -> Option<StzString> {
    str_replace_nth_cs(h, old, new, n, 1)
}

pub fn string_insert_cp(h: Option<&StzString>, cp_pos: i32, s: &[u8]) {
    str_insert_cp(h, cp_pos, s);
}

/// Registered twice in a row by the Zig table, as stzenginestringremove; one function.
pub fn string_remove(h: Option<&StzString>, s: &[u8]) -> Option<StzString> {
    str_remove_cs(h, s, 1)
}

pub fn string_remove_char_at(h: Option<&StzString>, cp_index: usize) -> Option<StzString> {
    str_remove_range(h, cp_index, 1)
}

/// The codepoints of a type removed: 0 letter, 1 digit, 2 space, 3 upper, 4 lower, 5 neither letter, digit nor space;
/// any other type removes nothing.
pub fn string_remove_chars_of_type(h: Option<&StzString>, char_type: i32) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let cp_len = utf8_seq_len(bytes[i]).unwrap_or(1);
        let cp_end = (i + cp_len).min(bytes.len());
        let cp = decode_codepoint(&bytes, i, cp_len);
        let is_type = match char_type {
            0 => unicode::is_letter(cp) != 0,
            1 => unicode::is_digit(cp) != 0,
            2 => unicode::is_space(cp) != 0,
            3 => unicode::is_upper(cp) != 0,
            4 => unicode::is_lower(cp) != 0,
            5 => unicode::is_letter(cp) == 0 && unicode::is_digit(cp) == 0 && unicode::is_space(cp) == 0,
            _ => false,
        };
        if !is_type {
            out.extend_from_slice(&bytes[i..cp_end]);
        }
        i += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// The codepoint at `cp_index` (counted from 1) replaced by `replacement`; the whole text below 1.
pub fn string_replace_char_at(h: Option<&StzString>, cp_index: i32, replacement: &[u8]) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    if i64::from(cp_index) < INDEX_BASE {
        return Some(StzString::from_vec(bytes.to_vec()));
    }
    let idx = to_internal(i64::from(cp_index));
    let mut out = Vec::new();
    let mut cp_count = 0;
    let mut i = 0;
    while i < bytes.len() {
        let cp_len = utf8_seq_len(bytes[i]).unwrap_or(1);
        let cp_end = (i + cp_len).min(bytes.len());
        if cp_count == idx {
            out.extend_from_slice(replacement);
        } else {
            out.extend_from_slice(&bytes[i..cp_end]);
        }
        cp_count += 1;
        i += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// Each codepoint equal to the one before it dropped (codepoints validated; the walk stops at a bad one).
pub fn string_remove_consecutive_duplicates(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    let mut out = Vec::new();
    let mut prev: u32 = 0x10FFFF;
    let mut off = 0;
    while off < buf.len() {
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        let Some(cp) = utf8_decode(&buf[off..off + cp_len]) else { break };
        if cp != prev {
            out.extend_from_slice(&buf[off..off + cp_len]);
            prev = cp;
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// Codepoints `from` to `to` (counted from 1, both included) replaced; None when either is below 1, they are
/// reversed, or `from` is past the end; `to` past the end reaches the end.
pub fn string_replace_substring(h: Option<&StzString>, from: i32, to: i32, rep_ptr: &[u8]) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if i64::from(from) < INDEX_BASE || i64::from(to) < INDEX_BASE {
        return None;
    }
    let f = to_internal(i64::from(from));
    let t = to_internal(i64::from(to));
    if t < f {
        return None;
    }
    let mut off = 0;
    let mut cp_i = 0;
    let mut start_byte = 0;
    let mut end_byte = buf.len();
    let mut found_start = false;
    while off < buf.len() {
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        if cp_i == f {
            start_byte = off;
            found_start = true;
        }
        if cp_i == t {
            end_byte = off + cp_len;
            break;
        }
        off += cp_len;
        cp_i += 1;
    }
    if !found_start {
        return None;
    }
    joined(&[&buf[..start_byte], rep_ptr, &buf[end_byte..]])
}

/// Each `old_cp` replaced by `new_cp`; None when `new_cp` is no codepoint.
pub fn string_replace_char(h: Option<&StzString>, old_cp: u32, new_cp: u32) -> Option<StzString> {
    let s = h?;
    // Zig's @intCast to u21 stops the host for a value past 2^21; here it is refused
    assert!(new_cp < (1 << 21), "a codepoint past 2^21");
    let c = char::from_u32(new_cp)?;
    let mut enc = [0u8; 4];
    let new_bytes = c.encode_utf8(&mut enc).as_bytes();
    let buf = s.slice();
    let mut out = Vec::new();
    let mut off = 0;
    while off < buf.len() {
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        let Some(cp) = utf8_decode(&buf[off..off + cp_len]) else { break };
        if cp == old_cp {
            out.extend_from_slice(new_bytes);
        } else {
            out.extend_from_slice(&buf[off..off + cp_len]);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

pub fn string_remove_first(h: Option<&StzString>, needle: &[u8]) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if needle.is_empty() || needle.len() > buf.len() {
        return copy_of(s);
    }
    match index_of(&buf, needle) {
        Some(pos) => joined(&[&buf[..pos], &buf[pos + needle.len()..]]),
        None => copy_of(s),
    }
}

pub fn string_remove_last(h: Option<&StzString>, needle: &[u8]) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if needle.is_empty() || needle.len() > buf.len() {
        return copy_of(s);
    }
    let mut last = None;
    let mut search_start = 0;
    while search_start + needle.len() <= buf.len() {
        match index_of(&buf[search_start..], needle) {
            Some(rel) => {
                last = Some(search_start + rel);
                search_start += rel + 1;
            }
            None => break,
        }
    }
    match last {
        Some(pos) => joined(&[&buf[..pos], &buf[pos + needle.len()..]]),
        None => copy_of(s),
    }
}

/// The occurrence `n` (counted from 0) removed.
pub fn string_remove_nth(h: Option<&StzString>, needle: &[u8], n: i32) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if needle.is_empty() || n < 0 || needle.len() > buf.len() {
        return copy_of(s);
    }
    let mut count = 0;
    let mut search_start = 0;
    while search_start + needle.len() <= buf.len() {
        match index_of(&buf[search_start..], needle) {
            Some(rel) => {
                if count == n {
                    let pos = search_start + rel;
                    return joined(&[&buf[..pos], &buf[pos + needle.len()..]]);
                }
                count += 1;
                search_start += rel + 1;
            }
            None => break,
        }
    }
    copy_of(s)
}

fn insert_each(h: Option<&StzString>, needle: &[u8], ins: &[u8], after: bool) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if needle.is_empty() {
        return copy_of(s);
    }
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        if pos + needle.len() <= buf.len() && &buf[pos..pos + needle.len()] == needle {
            if after {
                out.extend_from_slice(needle);
                out.extend_from_slice(ins);
            } else {
                out.extend_from_slice(ins);
                out.extend_from_slice(needle);
            }
            pos += needle.len();
        } else {
            out.push(buf[pos]);
            pos += 1;
        }
    }
    Some(StzString::from_vec(out))
}

fn insert_each_ci(h: Option<&StzString>, needle: &[u8], ins: &[u8], after: bool) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if needle.is_empty() {
        return copy_of(s);
    }
    let Some(ndl_folded) = casefold_alloc(needle) else { return copy_of(s) };
    let ndl_cp_count = utf8_codepoint_count(needle);
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let cp_byte_len = utf8_seq_len(buf[pos]).unwrap_or(1);
        let mut end = pos;
        let mut cp_i = 0;
        while cp_i < ndl_cp_count && end < buf.len() {
            end += utf8_seq_len(buf[end]).unwrap_or(1);
            cp_i += 1;
        }
        if cp_i == ndl_cp_count {
            // a lead byte's announced length can run past the end, which Zig slices anyway (and stops on)
            let candidate = &buf[pos..end];
            if casefold_alloc(candidate).is_some_and(|f| f == ndl_folded) {
                if after {
                    out.extend_from_slice(candidate);
                    out.extend_from_slice(ins);
                } else {
                    out.extend_from_slice(ins);
                    out.extend_from_slice(candidate);
                }
                pos = end;
                continue;
            }
        }
        let adv = cp_byte_len.min(buf.len() - pos);
        out.extend_from_slice(&buf[pos..pos + adv]);
        pos += adv;
    }
    Some(StzString::from_vec(out))
}

pub fn string_insert_before_each(h: Option<&StzString>, needle: &[u8], ins: &[u8]) -> Option<StzString> {
    insert_each(h, needle, ins, false)
}

pub fn string_insert_after_each(h: Option<&StzString>, needle: &[u8], ins: &[u8]) -> Option<StzString> {
    insert_each(h, needle, ins, true)
}

pub fn string_insert_before_each_cs(h: Option<&StzString>, needle: &[u8], ins: &[u8], case: i32) -> Option<StzString> {
    if case != 0 { insert_each(h, needle, ins, false) } else { insert_each_ci(h, needle, ins, false) }
}

pub fn string_insert_after_each_cs(h: Option<&StzString>, needle: &[u8], ins: &[u8], case: i32) -> Option<StzString> {
    if case != 0 { insert_each(h, needle, ins, true) } else { insert_each_ci(h, needle, ins, true) }
}

pub fn string_remove_prefix(h: Option<&StzString>, pfx: &[u8]) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if pfx.is_empty() || pfx.len() > buf.len() {
        return copy_of(s);
    }
    if buf.starts_with(pfx) { str_from(&buf[pfx.len()..]) } else { copy_of(s) }
}

pub fn string_remove_suffix(h: Option<&StzString>, sfx: &[u8]) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if sfx.is_empty() || sfx.len() > buf.len() {
        return copy_of(s);
    }
    if buf.ends_with(sfx) { str_from(&buf[..buf.len() - sfx.len()]) } else { copy_of(s) }
}

/// `cp_count` codepoints from `cp_pos` (counted from 1) replaced by `rep`; the whole text when the position is below 1,
/// the count is not above 0, or the position is past the end.
pub fn string_replace_at(h: Option<&StzString>, cp_pos: i32, cp_count: i32, rep: &[u8]) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if i64::from(cp_pos) < INDEX_BASE || cp_count <= 0 {
        return copy_of(s);
    }
    let target_start = to_internal(i64::from(cp_pos));
    let target_count = usize::try_from(cp_count).expect("checked above");
    let mut off = 0;
    let mut cp_idx = 0;
    let mut start_byte = 0;
    let mut end_byte = 0;
    let mut found_start = false;
    while off < buf.len() {
        if cp_idx == target_start {
            start_byte = off;
            found_start = true;
        }
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        off += cp_len;
        cp_idx += 1;
        if found_start && cp_idx == target_start + target_count {
            end_byte = off;
            break;
        }
    }
    if !found_start {
        return copy_of(s);
    }
    if end_byte == 0 {
        end_byte = off;
    }
    joined(&[&buf[..start_byte], rep, &buf[end_byte..]])
}

/// Every codepoint for which unicode's is_space holds removed (codepoints validated; the walk stops at a bad one).
pub fn string_remove_whitespace(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let mut out = Vec::new();
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        let Some(cp) = utf8_decode(&src[off..off + cp_len]) else { break };
        if unicode::is_space(i32::try_from(cp).expect("a codepoint below 2^21")) == 0 {
            out.extend_from_slice(&src[off..off + cp_len]);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// The codepoints of `chars` removed (a codepoint of `chars` is cut by its lead byte; the walk of `chars` stops at a
/// byte that leads nothing).
pub fn string_strip_chars(h: Option<&StzString>, chars: &[u8]) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() || chars.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        let cp = &src[off..off + cp_len];
        if !in_charset(cp, chars) {
            out.extend_from_slice(cp);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// Only the codepoints of `chars` kept.
pub fn string_keep_chars(h: Option<&StzString>, chars: &[u8]) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() || chars.is_empty() {
        return str_new();
    }
    let mut out = Vec::new();
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        let cp = &src[off..off + cp_len];
        if in_charset(cp, chars) {
            out.extend_from_slice(cp);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// Two replacements in one scan: at each byte `old1` is tried first, then `old2`.
pub fn string_replace2(h: Option<&StzString>, old1: &[u8], new1: &[u8], old2: &[u8], new2: &[u8]) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let mut out = Vec::new();
    let mut off = 0;
    while off < src.len() {
        if !old1.is_empty() && off + old1.len() <= src.len() && &src[off..off + old1.len()] == old1 {
            out.extend_from_slice(new1);
            off += old1.len();
            continue;
        }
        if !old2.is_empty() && off + old2.len() <= src.len() && &src[off..off + old2.len()] == old2 {
            out.extend_from_slice(new2);
            off += old2.len();
            continue;
        }
        out.push(src[off]);
        off += 1;
    }
    Some(StzString::from_vec(out))
}

/// Each codepoint of `chars` replaced by `repl`.
pub fn string_replace_any_char(h: Option<&StzString>, chars: &[u8], repl: &[u8]) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    if chars.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        let cp = &src[off..off + cp_len];
        if in_charset(cp, chars) {
            out.extend_from_slice(repl);
        } else {
            out.extend_from_slice(cp);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

pub fn string_remove_between(h: Option<&StzString>, open: &[u8], close: &[u8]) -> Option<StzString> {
    str_replace_between(h, open, close, b"")
}

pub fn string_remove_between_all(h: Option<&StzString>, open: &[u8], close: &[u8]) -> Option<StzString> {
    str_replace_between(h, open, close, b"")
}

pub fn string_replace_between(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8]) -> Option<StzString> {
    str_replace_between(h, open, close, rep)
}

pub fn string_replace_between_all(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8]) -> Option<StzString> {
    str_replace_between(h, open, close, rep)
}

/// The ASCII vowels removed (a multibyte codepoint is kept; the walk stops at a byte that leads nothing).
pub fn string_remove_vowels(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        if cp_len == 1 && matches!(src[off], b'a' | b'e' | b'i' | b'o' | b'u' | b'A' | b'E' | b'I' | b'O' | b'U') {
            off += 1;
            continue;
        }
        out.extend_from_slice(&src[off..off + cp_len]);
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// Each word (a run between spaces and tabs) seen before dropped; the words kept joined by one space.
pub fn string_remove_duplicate_words(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut seen: std::collections::HashSet<&[u8]> = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut first = true;
    let mut off = 0;
    while off < src.len() {
        while off < src.len() && (src[off] == b' ' || src[off] == b'\t') {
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
        if seen.insert(word) {
            if !first {
                out.push(b' ');
            }
            out.extend_from_slice(word);
            first = false;
        }
    }
    Some(StzString::from_vec(out))
}

/// ASCII punctuation (! to /, : to @, [ to `, { to ~) removed.
pub fn string_remove_punctuation(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        if cp_len == 1 {
            let c = src[off];
            if !matches!(c, b'!'..=b'/' | b':'..=b'@' | b'['..=b'`' | b'{'..=b'~') {
                out.push(c);
            }
        } else {
            out.extend_from_slice(&src[off..off + cp_len]);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// The word `n` (counted from 1) removed, the others joined by one space; the text as it is when there is no such
/// word.
pub fn string_remove_nth_word(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if i64::from(n) < INDEX_BASE {
        return Some(StzString::from_vec(src.to_vec()));
    }
    let target = to_internal(i64::from(n));
    let words = space_words(&src);
    if target >= words.len() {
        return Some(StzString::from_vec(src.to_vec()));
    }
    let kept: Vec<&[u8]> = words.iter().enumerate().filter(|&(i, _)| i != target).map(|(_, &(a, b))| &src[a..b]).collect();
    Some(StzString::from_vec(kept.join(&b' ')))
}

/// `word` inserted as the word `n` (counted from 1; at the start below 1, at the end past the last), all words joined
/// by one space.
pub fn string_insert_word_at(h: Option<&StzString>, n: i32, word: &[u8]) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    // the bridge passes the word's length as a c_int (@intCast)
    let _ = i32::try_from(word.len()).expect("a text past 2^31 bytes");
    let target = if i64::from(n) >= INDEX_BASE { to_internal(i64::from(n)) } else { 0 };
    let words = space_words(&src);
    let insert_pos = target.min(words.len());
    let mut parts: Vec<&[u8]> = words.iter().map(|&(a, b)| &src[a..b]).collect();
    parts.insert(insert_pos, word);
    Some(StzString::from_vec(parts.join(&b' ')))
}

pub fn string_replace_first_between(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8]) -> Option<StzString> {
    str_replace_first_between(h, open, close, rep)
}

/// The span `nth` (counted from 0) replaced.
pub fn string_replace_nth_between(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8], nth: i32) -> Option<StzString> {
    replace_nth_between(h, open, close, rep, Some(nth))
}

pub fn string_replace_last_between(h: Option<&StzString>, open: &[u8], close: &[u8], rep: &[u8]) -> Option<StzString> {
    str_replace_last_between(h, open, close, rep)
}

pub fn string_remove_first_between(h: Option<&StzString>, open: &[u8], close: &[u8]) -> Option<StzString> {
    str_replace_first_between(h, open, close, b"")
}

pub fn string_remove_nth_between(h: Option<&StzString>, open: &[u8], close: &[u8], nth: i32) -> Option<StzString> {
    replace_nth_between(h, open, close, b"", Some(nth))
}

pub fn string_remove_last_between(h: Option<&StzString>, open: &[u8], close: &[u8]) -> Option<StzString> {
    str_replace_last_between(h, open, close, b"")
}

/// The lines holding only spaces, tabs and carriage returns dropped; the others joined by line feeds.
pub fn string_remove_blank_lines(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut kept: Vec<&[u8]> = Vec::new();
    for line in src.split(|&b| b == b'\n') {
        if !line.iter().all(|&c| c == b' ' || c == b'\t' || c == b'\r') {
            kept.push(line);
        }
    }
    Some(StzString::from_vec(kept.join(&b'\n')))
}

pub fn string_replace_cs(h: Option<&StzString>, old: &[u8], new: &[u8], case: i32) {
    str_replace_cs(h, old, new, case);
}

pub fn string_remove_cs(h: Option<&StzString>, s: &[u8], case: i32) -> Option<StzString> {
    str_remove_cs(h, s, case)
}

pub fn string_replace_first_cs(h: Option<&StzString>, old: &[u8], new: &[u8], case: i32) -> Option<StzString> {
    str_replace_first_cs(h, old, new, case)
}

pub fn string_replace_last_cs(h: Option<&StzString>, old: &[u8], new: &[u8], case: i32) -> Option<StzString> {
    str_replace_last_cs(h, old, new, case)
}

pub fn string_replace_nth_cs(h: Option<&StzString>, old: &[u8], new: &[u8], n: i32, case: i32) -> Option<StzString> {
    str_replace_nth_cs(h, old, new, n, case)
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

    // the cases of replace.zig's own tests, one for one
    #[test]
    fn replace_zig_cases() {
        assert_eq!(text(string_replace_range(Some(&s("Hello World")), 6, 1, b"_")), "Hello_World");
        let h = s("hello world hello");
        string_replace(Some(&h), b"hello", b"hi");
        assert_eq!(h.to_vec(), b"hi world hi");
        assert_eq!(text(string_replace_first(Some(&s("abcabc")), b"abc", b"XY")), "XYabc");
        assert_eq!(text(string_replace_last(Some(&s("abcabc")), b"abc", b"XY")), "abcXY");
        assert_eq!(text(string_remove_range(Some(&s("Hello World")), 7, 5)), "Hello ");
        assert_eq!(text(string_remove(Some(&s("banana")), b"an")), "ba");
        assert_eq!(text(string_remove_prefix(Some(&s("Hello World")), b"Hello ")), "World");
        assert_eq!(text(string_remove_suffix(Some(&s("Hello World")), b" World")), "Hello");
        assert_eq!(text(string_strip_chars(Some(&s("hello world!")), b"lo")), "he wrd!");
        assert_eq!(text(string_replace_between(Some(&s("hello [world] bye")), b"[", b"]", b"REPLACED")), "hello REPLACED bye");
        assert_eq!(text(string_replace_between(Some(&s("a[x]b[y]c[z]d")), b"[", b"]", b"!")), "a!b!c!d");
        assert_eq!(text(string_replace_between(Some(&s("hello world")), b"[", b"]", b"X")), "hello world");
        assert_eq!(text(string_remove_between(Some(&s("a[x]b[y]c")), b"[", b"]")), "abc");
        assert_eq!(text(string_replace_nth_between(Some(&s("a[x]b[y]c[z]d")), b"[", b"]", b"!", 1)), "a[x]b!c[z]d");
        assert_eq!(text(string_replace_last_between(Some(&s("a[x]b[y]c[z]d")), b"[", b"]", b"!")), "a[x]b[y]c!d");
        assert_eq!(text(string_remove_nth_between(Some(&s("a[x]b[y]c[z]d")), b"[", b"]", 0)), "ab[y]c[z]d");
        assert_eq!(text(string_remove_last_between(Some(&s("a[x]b[y]c[z]d")), b"[", b"]")), "a[x]b[y]cd");
        assert_eq!(text(string_remove_vowels(Some(&s("Hello World")))), "Hll Wrld");
    }

    #[test]
    fn words_cases_and_lists() {
        let h = s("Hello HELLO hello");
        string_replace_cs(Some(&h), b"hello", b"x", 0);
        assert_eq!(h.to_vec(), b"x x x");
        assert_eq!(text(string_replace_many_cs(Some(&s("a cat and a dog")), b"cat\0dog", b"dog\0cat", 1)), "a dog and a cat");
        assert_eq!(text(string_replace_many_cs(Some(&s("CAT")), b"cat\0", b"", 0)), "");
        assert_eq!(text(string_replace_nth(Some(&s("ababab")), b"ab", b"X", 2)), "abXab");
        assert_eq!(text(string_remove_nth(Some(&s("ababab")), b"ab", 2)), "abab");
        assert_eq!(text(string_remove_nth_word(Some(&s("one two three")), 2)), "one three");
        assert_eq!(text(string_insert_word_at(Some(&s("one three")), 2, b"two")), "one two three");
        assert_eq!(text(string_insert_word_at(Some(&s("a b")), 9, b"z")), "a b z");
        assert_eq!(text(string_remove_duplicate_words(Some(&s("a b a\tc b")))), "a b c");
        assert_eq!(text(string_remove_blank_lines(Some(&s("a\n  \nb\n\t\r\nc")))), "a\nb\nc");
        assert_eq!(text(string_insert_before_each_cs(Some(&s("aXbx")), b"x", b"-", 0)), "a-Xb-x");
        assert_eq!(text(string_replace_char(Some(&s("a-b-c")), u32::from('-'), u32::from('é'))), "aébéc");
        assert_eq!(text(string_replace_at(Some(&s("héllo")), 2, 3, b"EL")), "hELo");
        assert!(string_replace_substring(Some(&s("abc")), 3, 2, b"x").is_none());
        assert_eq!(text(string_replace_substring(Some(&s("abcdef")), 2, 4, b"-")), "a-ef");
        // a word list past 256 words keeps every word (Zig reads the first 256)
        let many: Vec<String> = (0..300).map(|i| format!("w{i}")).collect();
        let joined_words = many.join(" ");
        let r = text(string_remove_nth_word(Some(&s(&joined_words)), 1));
        assert_eq!(r.split(' ').count(), 299);
        let h = s("héllo");
        string_insert_cp(Some(&h), 3, b"X");
        assert_eq!(h.to_vec(), "héXllo".as_bytes());
    }
}
