//! Part C of STRING-SPLIT-01: the trim, pad and space functions of the string group, ported from
//! `engine/src/string/trim.zig` and their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for
//! function.
//!
//! Units, as trim.zig counts them: `pad_left`, `pad_right`, `center`, `center_pad`, `ljust`, `rjust` and `z_fill` take
//! a width in CODEPOINTS; `left_pad` and `right_pad` take a width in BYTES and pad with one byte, the first byte of
//! their pad text read as a C string (so the empty text pads with NUL); `indent`, `tab_expand` and `expand_tabs` count
//! spaces. A space is unicode's is_space unless a function names its bytes (`simplify` trims only ASCII spaces at the
//! end, `normalize_spaces` collapses only spaces and tabs).
//!
//! Difference from the Zig column: `center` with a pad codepoint past 2^21 stops the Zig host (its cast to u21); here
//! the call is refused.

use crate::core::{StzString, decode_codepoint, str_from, str_new, utf8_codepoint_count, utf8_decode, utf8_seq_len};
use crate::unicode;

/// Zig's str_copy: the same bytes, unchecked.
fn copy_of(s: &StzString) -> Option<StzString> {
    Some(StzString::from_vec(s.to_vec()))
}

/// unicode's is_space of the codepoint at `pos`, decoded as Zig decodes it unchecked (a byte that leads nothing is read
/// as itself; a codepoint running past the end as 0).
fn space_at(bytes: &[u8], pos: usize, cp_len: usize) -> bool {
    unicode::is_space(decode_codepoint(bytes, pos, cp_len)) != 0
}

/// The codepoints of a charset, cut by their announced length; false at a byte that leads nothing or a cut codepoint.
fn in_char_set(cp_slice: &[u8], char_set: &[u8]) -> bool {
    let mut off = 0;
    while off < char_set.len() {
        let Some(cp_len) = utf8_seq_len(char_set[off]) else { return false };
        if off + cp_len > char_set.len() {
            return false;
        }
        if cp_len == cp_slice.len() && &char_set[off..off + cp_len] == cp_slice {
            return true;
        }
        off += cp_len;
    }
    false
}

/// The codepoints a validated walk counts, stopping at a byte that leads nothing or a cut codepoint.
fn walk_count(buf: &[u8]) -> usize {
    let mut count = 0;
    let mut off = 0;
    while off < buf.len() {
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        count += 1;
        off += cp_len;
    }
    count
}

/// A width from the host: the number itself when above 0, None otherwise.
fn positive(width: i32) -> Option<usize> {
    if width > 0 { usize::try_from(width).ok() } else { None }
}

fn repeated(unit: &[u8], times: usize) -> Vec<u8> {
    unit.repeat(times)
}

// ---- trim --------------------------------------------------------------------------------------------------------------

/// The leading spaces removed; the empty string for no string.
pub fn string_trim_left(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let mut i = 0;
    while i < src.len() {
        let cp_len = utf8_seq_len(src[i]).unwrap_or(1);
        if !space_at(&src, i, cp_len) {
            break;
        }
        i += cp_len;
    }
    str_from(&src[i..])
}

/// The trailing spaces removed; the empty string for no string.
pub fn string_trim_right(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let mut end = src.len();
    while end > 0 {
        let mut back = end - 1;
        while back > 0 && src[back] & 0xC0 == 0x80 {
            back -= 1;
        }
        let cp_len = utf8_seq_len(src[back]).unwrap_or(1);
        if !space_at(&src, back, cp_len) {
            break;
        }
        end = back;
    }
    str_from(&src[..end])
}

pub fn string_trim(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let mut start = 0;
    while start < bytes.len() {
        let cp_len = utf8_seq_len(bytes[start]).unwrap_or(1);
        if !space_at(&bytes, start, cp_len) {
            break;
        }
        start += cp_len;
    }
    let mut end = bytes.len();
    while end > start {
        let mut back = end - 1;
        while back > start && bytes[back] & 0xC0 == 0x80 {
            back -= 1;
        }
        let cp_len = utf8_seq_len(bytes[back]).unwrap_or(1);
        if !space_at(&bytes, back, cp_len) {
            break;
        }
        end = back;
    }
    str_from(&bytes[start..end])
}

/// The codepoints of `chars` removed from both ends.
pub fn string_trim_chars(h: Option<&StzString>, chars: &[u8]) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() || chars.is_empty() {
        return str_from(&src);
    }
    let mut start = 0;
    while start < src.len() {
        let Some(cp_len) = utf8_seq_len(src[start]) else { break };
        if start + cp_len > src.len() {
            break;
        }
        if !in_char_set(&src[start..start + cp_len], chars) {
            break;
        }
        start += cp_len;
    }
    let mut end = src.len();
    while end > start {
        let mut back = end - 1;
        while back > start && src[back] & 0xC0 == 0x80 {
            back -= 1;
        }
        let Some(cp_len) = utf8_seq_len(src[back]) else { break };
        if back + cp_len != end {
            break;
        }
        if !in_char_set(&src[back..back + cp_len], chars) {
            break;
        }
        end = back;
    }
    str_from(&src[start..end])
}

/// The ASCII spaces (space, tab, line feed, carriage return) and the leading Unicode spaces trimmed, every run of
/// spaces inside made one space.
pub fn string_simplify(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let is_ascii_ws = |b: u8| b == b' ' || b == b'\t' || b == b'\n' || b == b'\r';
    let mut start = 0;
    while start < bytes.len() {
        let b = bytes[start];
        if is_ascii_ws(b) {
            start += 1;
        } else if b < 128 {
            break;
        } else {
            let cp_len = utf8_seq_len(b).unwrap_or(1);
            if space_at(&bytes, start, cp_len) {
                start += cp_len;
            } else {
                break;
            }
        }
    }
    let mut end = bytes.len();
    while end > start && is_ascii_ws(bytes[end - 1]) {
        end -= 1;
    }
    let mut out = Vec::new();
    let mut i = start;
    let mut in_space = false;
    while i < end {
        let b = bytes[i];
        if is_ascii_ws(b) {
            if !in_space {
                out.push(b' ');
                in_space = true;
            }
            i += 1;
        } else if b >= 128 {
            let cp_len = utf8_seq_len(b).unwrap_or(1);
            let cp_end = (i + cp_len).min(end);
            if space_at(&bytes, i, cp_len) {
                if !in_space {
                    out.push(b' ');
                    in_space = true;
                }
            } else {
                out.extend_from_slice(&bytes[i..cp_end]);
                in_space = false;
            }
            i += cp_len;
        } else {
            out.push(b);
            in_space = false;
            i += 1;
        }
    }
    Some(StzString::from_vec(out))
}

// ---- pad and justify ---------------------------------------------------------------------------------------------------

fn pad_to(h: Option<&StzString>, target_cp_count: i32, pad: &[u8], before: bool) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let current_cp = utf8_codepoint_count(&src);
    let target = positive(target_cp_count).unwrap_or(0);
    if current_cp >= target {
        return str_from(&src);
    }
    let pad_slice: &[u8] = if pad.is_empty() { b" " } else { pad };
    let padding = repeated(pad_slice, target - current_cp);
    let parts: [&[u8]; 2] = if before { [&padding[..], &src[..]] } else { [&src[..], &padding[..]] };
    Some(StzString::from_vec(parts.concat()))
}

/// The pad text repeated before the string until it counts `target` codepoints (one space when the pad is empty).
pub fn string_pad_left(h: Option<&StzString>, target: i32, pad_s: &[u8]) -> Option<StzString> {
    pad_to(h, target, pad_s, true)
}

pub fn string_pad_right(h: Option<&StzString>, target: i32, pad_s: &[u8]) -> Option<StzString> {
    pad_to(h, target, pad_s, false)
}

/// Centred in `width` codepoints with the pad codepoint, the odd one on the right; None for a width below 0 or a pad
/// that is no codepoint.
pub fn string_center(h: Option<&StzString>, width: i32, pad_char: u32) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    let tw = usize::try_from(width).ok()?;
    let cp_count = walk_count(&buf);
    if cp_count >= tw {
        return copy_of(s);
    }
    let total_pad = tw - cp_count;
    let left = total_pad / 2;
    let right = total_pad - left;
    // Zig's @intCast to u21 stops the host for a value past 2^21; here it is refused
    assert!(pad_char < (1 << 21), "a codepoint past 2^21");
    let c = char::from_u32(pad_char)?;
    let mut enc = [0u8; 4];
    let pad = c.encode_utf8(&mut enc).as_bytes();
    Some(StzString::from_vec([repeated(pad, left).as_slice(), &buf[..], repeated(pad, right).as_slice()].concat()))
}

/// Centred in `width` codepoints with the pad text, the odd one on the right; the string as it is for an empty pad.
pub fn string_center_pad(h: Option<&StzString>, width: i32, pad: &[u8]) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let Some(w) = positive(width) else { return str_from(&src) };
    let cp_count = utf8_codepoint_count(&src);
    if cp_count >= w || pad.is_empty() {
        return str_from(&src);
    }
    let total_pad = w - cp_count;
    let left = total_pad / 2;
    let right = total_pad - left;
    Some(StzString::from_vec([repeated(pad, left).as_slice(), &src[..], repeated(pad, right).as_slice()].concat()))
}

/// Zeros before the string until it counts `width` codepoints.
pub fn string_z_fill(h: Option<&StzString>, width: i32) -> Option<StzString> {
    let s = h?;
    let Some(w) = positive(width) else { return copy_of(s) };
    let buf = s.slice();
    let cp_count = walk_count(&buf);
    if cp_count >= w {
        return copy_of(s);
    }
    Some(StzString::from_vec([repeated(b"0", w - cp_count).as_slice(), &buf[..]].concat()))
}

fn justify(h: Option<&StzString>, width: i32, pad: &[u8], pad_after: bool) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let Some(w) = positive(width) else { return str_from(&src) };
    let cp_count = utf8_codepoint_count(&src);
    if cp_count >= w || pad.is_empty() {
        return str_from(&src);
    }
    let padding = repeated(pad, w - cp_count);
    let parts: [&[u8]; 2] = if pad_after { [&src[..], &padding[..]] } else { [&padding[..], &src[..]] };
    Some(StzString::from_vec(parts.concat()))
}

/// The pad text repeated after the string, once per codepoint it lacks to count `width` (the pad text whole each time).
pub fn string_ljust(h: Option<&StzString>, width: i32, pad: &[u8]) -> Option<StzString> {
    justify(h, width, pad, true)
}

pub fn string_rjust(h: Option<&StzString>, width: i32, pad: &[u8]) -> Option<StzString> {
    justify(h, width, pad, false)
}

/// The first byte of the pad text read as a C string: NUL for the empty text.
fn c_first_byte(pad: &[u8]) -> u8 {
    pad.first().copied().unwrap_or(0)
}

/// One byte repeated before the string until it holds `width` BYTES.
pub fn string_left_pad(h: Option<&StzString>, width: i32, u8: &[u8]) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let w = usize::try_from(width).unwrap_or(0);
    if src.len() >= w {
        return Some(StzString::from_vec(src.to_vec()));
    }
    Some(StzString::from_vec([vec![c_first_byte(u8); w - src.len()].as_slice(), &src[..]].concat()))
}

pub fn string_right_pad(h: Option<&StzString>, width: i32, u8: &[u8]) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let w = usize::try_from(width).unwrap_or(0);
    if src.len() >= w {
        return Some(StzString::from_vec(src.to_vec()));
    }
    Some(StzString::from_vec([&src[..], vec![c_first_byte(u8); w - src.len()].as_slice()].concat()))
}

// ---- lines and tabs ----------------------------------------------------------------------------------------------------

/// `spaces` spaces at the start and after each line feed.
pub fn string_indent(h: Option<&StzString>, spaces: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    let Some(n) = positive(spaces) else { return str_from(&src) };
    let mut out = vec![b' '; n];
    for &byte in src.iter() {
        out.push(byte);
        if byte == b'\n' {
            out.extend(std::iter::repeat_n(b' ', n));
        }
    }
    Some(StzString::from_vec(out))
}

/// The indent (spaces and tabs, one byte each) common to the lines that hold more than it removed from every line;
/// a line no longer than it becomes empty.
pub fn string_dedent(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let mut min_indent = usize::MAX;
    for line in src.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let indent = line.iter().take_while(|&&c| c == b' ' || c == b'\t').count();
        if indent < line.len() {
            min_indent = min_indent.min(indent);
        }
    }
    if min_indent == usize::MAX || min_indent == 0 {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut lines = src.split(|&b| b == b'\n').peekable();
    while let Some(line) = lines.next() {
        if line.len() > min_indent {
            out.extend_from_slice(&line[min_indent..]);
        }
        if lines.peek().is_some() {
            out.push(b'\n');
        }
    }
    Some(StzString::from_vec(out))
}

/// Each tab made `tw` spaces; the string as it is for a width below 1.
pub fn string_tab_expand(h: Option<&StzString>, tw: i32) -> Option<StzString> {
    let s = h?;
    let Some(n) = positive(tw) else { return copy_of(s) };
    Some(StzString::from_vec(expanded(&s.slice(), n)))
}

/// Each tab made `ts` spaces, 4 for a size below 1.
pub fn string_expand_tabs(h: Option<&StzString>, ts: i32) -> Option<StzString> {
    let s = h?;
    let n = positive(ts).unwrap_or(4);
    Some(StzString::from_vec(expanded(&s.slice(), n)))
}

fn expanded(src: &[u8], n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    for &c in src {
        if c == b'\t' {
            out.extend(std::iter::repeat_n(b' ', n));
        } else {
            out.push(c);
        }
    }
    out
}

// ---- spaces and runs ---------------------------------------------------------------------------------------------------

/// Every run of Unicode spaces made one space, none at either end.
pub fn string_collapse_spaces(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::new();
    let mut prev_was_space = true;
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        if space_at(&src, off, cp_len) {
            if !prev_was_space {
                out.push(b' ');
            }
            prev_was_space = true;
        } else {
            out.extend_from_slice(&src[off..off + cp_len]);
            prev_was_space = false;
        }
        off += cp_len;
    }
    if out.last() == Some(&b' ') {
        out.pop();
    }
    Some(StzString::from_vec(out))
}

/// Every run of spaces and tabs made one space, none at either end.
pub fn string_normalize_spaces(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::with_capacity(src.len());
    let mut prev_space = true;
    for &c in src.iter() {
        if c == b' ' || c == b'\t' {
            if !prev_space {
                out.push(b' ');
                prev_space = true;
            }
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    if out.last() == Some(&b' ') {
        out.pop();
    }
    Some(StzString::from_vec(out))
}

/// Every run of one codepoint made one (codepoints validated; the walk stops at a bad one).
pub fn string_squeeze(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let mut out = Vec::new();
    let mut prev: Option<u32> = None;
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        let Some(cp) = utf8_decode(&src[off..off + cp_len]) else { break };
        if prev != Some(cp) {
            out.extend_from_slice(&src[off..off + cp_len]);
            prev = Some(cp);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// Every run of the codepoint `cp` made one.
pub fn string_squeeze_char(h: Option<&StzString>, cp: u32) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    let mut out = Vec::new();
    let mut prev_was_target = false;
    let mut off = 0;
    while off < buf.len() {
        let Some(cp_len) = utf8_seq_len(buf[off]) else { break };
        if off + cp_len > buf.len() {
            break;
        }
        let Some(cp_val) = utf8_decode(&buf[off..off + cp_len]) else { break };
        if cp_val == cp {
            if !prev_was_target {
                out.extend_from_slice(&buf[off..off + cp_len]);
                prev_was_target = true;
            }
        } else {
            out.extend_from_slice(&buf[off..off + cp_len]);
            prev_was_target = false;
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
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

    // the cases of trim.zig's own tests, one for one
    #[test]
    fn trim_zig_cases() {
        assert_eq!(text(string_trim_left(Some(&s("   hello")))), "hello");
        assert_eq!(text(string_trim_left(Some(&s("hello   ")))), "hello   ");
        assert_eq!(text(string_trim_right(Some(&s("hello   ")))), "hello");
        assert_eq!(text(string_trim_right(Some(&s("   hello")))), "   hello");
        assert_eq!(text(string_trim(Some(&s("  hello  ")))), "hello");
        assert_eq!(text(string_trim(Some(&s("\t\nhello\n\t")))), "hello");
        assert_eq!(text(string_trim(Some(&s("   \t\n  ")))), "");
        assert!(string_trim(None).is_none());
        assert_eq!(text(string_trim_chars(Some(&s("***hello***")), b"*")), "hello");
        assert_eq!(text(string_trim_chars(Some(&s("+-hello-+")), b"+-")), "hello");
        assert_eq!(text(string_trim_chars(Some(&s("hello")), b"")), "hello");
        assert_eq!(text(string_simplify(Some(&s("  hello   world  ")))), "hello world");
        assert_eq!(text(string_simplify(Some(&s("hello\t\tworld\n\nfoo")))), "hello world foo");
        assert_eq!(text(string_pad_left(Some(&s("42")), 5, b"0")), "00042");
        assert_eq!(text(string_pad_left(Some(&s("hello")), 3, b" ")), "hello");
        assert_eq!(text(string_pad_right(Some(&s("hi")), 5, b".")), "hi...");
        assert_eq!(text(string_center_pad(Some(&s("hi")), 6, b".")), "..hi..");
        assert_eq!(text(string_center_pad(Some(&s("x")), 4, b"-")), "-x--");
        assert_eq!(text(string_z_fill(Some(&s("7")), 4)), "0007");
        assert_eq!(text(string_z_fill(Some(&s("12345")), 3)), "12345");
        assert_eq!(text(string_ljust(Some(&s("hi")), 5, b" ")), "hi   ");
        assert_eq!(text(string_rjust(Some(&s("hi")), 5, b" ")), "   hi");
        assert_eq!(text(string_left_pad(Some(&s("42")), 5, b"0")), "00042");
        assert_eq!(text(string_right_pad(Some(&s("hi")), 5, b".")), "hi...");
        assert_eq!(text(string_indent(Some(&s("line1\nline2")), 4)), "    line1\n    line2");
        assert_eq!(text(string_dedent(Some(&s("    line1\n    line2\n    line3")))), "line1\nline2\nline3");
        assert_eq!(text(string_dedent(Some(&s("    deep\n  shallow\n      deeper")))), "  deep\nshallow\n    deeper");
        assert_eq!(text(string_tab_expand(Some(&s("a\tb\tc")), 4)), "a    b    c");
        assert_eq!(text(string_expand_tabs(Some(&s("x\ty")), 2)), "x  y");
        assert_eq!(text(string_collapse_spaces(Some(&s("  hello    world  ")))), "hello world");
        assert_eq!(text(string_normalize_spaces(Some(&s("  hello\t\tworld  ")))), "hello world");
        assert_eq!(text(string_squeeze(Some(&s("aaabbbccc")))), "abc");
        assert_eq!(text(string_squeeze(Some(&s("aabbcc  dd")))), "abc d");
        assert_eq!(text(string_squeeze_char(Some(&s("aaabbbccc")), u32::from('a'))), "abbbccc");
        assert_eq!(text(string_squeeze_char(Some(&s("hello   world")), u32::from(' '))), "hello world");
    }

    #[test]
    fn center_and_edges() {
        assert_eq!(text(string_center(Some(&s("ab")), 7, u32::from('*'))), "**ab***");
        assert_eq!(text(string_center(Some(&s("é")), 3, u32::from('·'))), "·é·");
        assert!(string_center(Some(&s("ab")), -1, u32::from('*')).is_none());
        assert!(string_center(Some(&s("ab")), 5, 0xD800).is_none());
        assert_eq!(text(string_left_pad(Some(&s("ab")), 4, b"")), "\0\0ab");
        assert_eq!(text(string_trim_left(None)), "");
        assert_eq!(text(string_simplify(Some(&s("\u{2003}a\u{2003}\u{2003}b\u{2003}")))), "a b ");
    }
}
