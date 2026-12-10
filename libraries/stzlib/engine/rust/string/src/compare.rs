//! Part E of STRING-SPLIT-01: the compare functions of the string group -- order, repeated prefixes and suffixes, the
//! common prefix and suffix of two strings, the characters they share or do not, and the Hamming weight -- ported
//! from `engine/src/string/compare.zig` and their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function
//! for function.
//!
//! The bridges read every string with `getHandle` (str_compare reads its second one with getcpointer, to the same
//! effect): the null handle 0 and Haro's empty text are no string. A string answer is a new handle, and Zig's null is
//! the null handle 0 (`optional`). Two handles may name the same string: every function here only reads them.
//!
//! A case argument of 0 compares through the Unicode case fold (`casefoldAlloc`, which answers nothing for an empty
//! text: a case-insensitive compare or common prefix of an empty text answers -2 or the null handle, as in Zig), or,
//! in the set operations, codepoint by codepoint through utf8proc's lower case; any other value compares as written.

use crate::core::{self, StzString, decode_codepoint};
use crate::inspect::lead_fits;
use crate::unicode;
use std::collections::HashSet;

/// compareBufs: the CODEPOINTS (strict walk) one by one; -2 at a codepoint either side cannot read.
fn compare_bufs(buf1: &[u8], buf2: &[u8]) -> i32 {
    let mut off1 = 0;
    let mut off2 = 0;
    while off1 < buf1.len() && off2 < buf2.len() {
        let Some(len1) = core::utf8_seq_len(buf1[off1]) else { return -2 };
        let Some(len2) = core::utf8_seq_len(buf2[off2]) else { return -2 };
        if off1 + len1 > buf1.len() || off2 + len2 > buf2.len() {
            return -2;
        }
        let Some(cp1) = core::utf8_decode(&buf1[off1..off1 + len1]) else { return -2 };
        let Some(cp2) = core::utf8_decode(&buf2[off2..off2 + len2]) else { return -2 };
        if cp1 < cp2 {
            return -1;
        }
        if cp1 > cp2 {
            return 1;
        }
        off1 += len1;
        off2 += len2;
    }
    if off1 < buf1.len() {
        return 1;
    }
    if off2 < buf2.len() {
        return -1;
    }
    0
}

/// stzenginestringcomparecs (ring_StringCompareCS): -1, 0 or 1 as the first text's CODEPOINTS order before, with or
/// after the second's; -2 for no string, a codepoint that cannot be read, or (case 0) a text with no case fold -- the
/// empty text among them.
pub fn string_compare_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> i32 {
    let Some(s1) = h1 else { return -2 };
    let Some(s2) = h2 else { return -2 };
    let b1 = s1.slice();
    let b2 = s2.slice();
    if case == 0 {
        let Some(f1) = core::casefold_alloc(&b1) else { return -2 };
        let Some(f2) = core::casefold_alloc(&b2) else { return -2 };
        return compare_bufs(&f1, &f2);
    }
    compare_bufs(&b1, &b2)
}

/// stzenginestringcompare (ring_StringCompare): comparecs with case 1.
pub fn string_compare(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    string_compare_cs(h1, h2, 1)
}

/// stzenginestringprefixcountcs (ring_StringPrefixCountCS): how many times the text repeats at the start, one copy
/// right after the other, compared as BYTES (case 0: each slice of the text's length through the case fold).
pub fn string_prefix_count_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    let Some(st) = h else { return 0 };
    let buf = st.slice();
    if s.is_empty() || buf.is_empty() {
        return 0;
    }
    let n = s.len();
    let mut count: i32 = 0;
    let mut off = 0;
    while off + n <= buf.len() {
        let piece = &buf[off..off + n];
        let matches = if case == 0 { core::ci_match(piece, s) } else { piece == s };
        if !matches {
            break;
        }
        count += 1;
        off += n;
    }
    count
}

/// stzenginestringprefixcount (ring_StringPrefixCount): prefixcountcs with case 1.
pub fn string_prefix_count(h: Option<&StzString>, pref_ptr: &[u8]) -> i32 {
    string_prefix_count_cs(h, pref_ptr, 1)
}

/// stzenginestringsuffixcountcs (ring_StringSuffixCountCS): how many times the text repeats at the end, as
/// prefixcountcs counts at the start.
pub fn string_suffix_count_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    let Some(st) = h else { return 0 };
    let buf = st.slice();
    if s.is_empty() || buf.is_empty() {
        return 0;
    }
    let n = s.len();
    let mut count: i32 = 0;
    let mut pos = buf.len();
    while pos >= n {
        let piece = &buf[pos - n..pos];
        let matches = if case == 0 { core::ci_match(piece, s) } else { piece == s };
        if !matches {
            break;
        }
        count += 1;
        pos -= n;
    }
    count
}

/// stzenginestringsuffixcount (ring_StringSuffixCount): suffixcountcs with case 1.
pub fn string_suffix_count(h: Option<&StzString>, suf_ptr: &[u8]) -> i32 {
    string_suffix_count_cs(h, suf_ptr, 1)
}

/// The first `cp_count` codepoints of `b` as a byte length, each a lead byte's announced length (the walk ends at a
/// byte that leads nothing).
fn lead_walk_bytes(b: &[u8], cp_count: usize) -> usize {
    let mut off = 0;
    let mut cp_i = 0;
    while cp_i < cp_count && off < b.len() {
        let Some(l) = core::utf8_seq_len(b[off]) else { break };
        off += l;
        cp_i += 1;
    }
    off
}

/// stzenginestringcommonprefixcs (ring_StringCommonPrefixCS): a new string of the first text's longest prefix the two
/// share, whole CODEPOINTS; case 0 finds it in the folded texts and takes as many codepoints of the first text as the
/// folded prefix holds. The null handle for no string, and (case 0) for a text with no case fold, the empty one among
/// them.
pub fn string_common_prefix_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> Option<StzString> {
    let s1 = h1?;
    let s2 = h2?;
    let b1 = s1.slice();
    let b2 = s2.slice();
    if case == 0 {
        let f1 = core::casefold_alloc(&b1)?;
        let f2 = core::casefold_alloc(&b2)?;
        let mut foff = 0;
        while foff < f1.len() && foff < f2.len() {
            let Some(fl1) = core::utf8_seq_len(f1[foff]) else { break };
            let Some(fl2) = core::utf8_seq_len(f2[foff]) else { break };
            if fl1 != fl2 || foff + fl1 > f1.len() || foff + fl2 > f2.len() {
                break;
            }
            if f1[foff..foff + fl1] != f2[foff..foff + fl2] {
                break;
            }
            foff += fl1;
        }
        let mut cp_count = 0;
        let mut off = 0;
        while off < foff && off < f1.len() {
            let Some(l) = core::utf8_seq_len(f1[off]) else { break };
            off += l;
            cp_count += 1;
        }
        let b1_off = lead_walk_bytes(&b1, cp_count);
        // on a text that is not UTF-8 the announced length of a codepoint cut by the end can pass the end: Zig's slice
        // b1[0..b1_off] then stops the host, and this one panics, which the seam refuses
        return Some(StzString::from_vec(b1[..b1_off].to_vec()));
    }
    let mut off = 0;
    let mut last_cp_end = 0;
    while off < b1.len() && off < b2.len() {
        let Some(len1) = core::utf8_seq_len(b1[off]) else { break };
        let Some(len2) = core::utf8_seq_len(b2[off]) else { break };
        if len1 != len2 || off + len1 > b1.len() || off + len2 > b2.len() {
            break;
        }
        if b1[off..off + len1] != b2[off..off + len2] {
            break;
        }
        off += len1;
        last_cp_end = off;
    }
    Some(StzString::from_vec(b1[..last_cp_end].to_vec()))
}

/// stzenginestringcommonprefix (ring_StringCommonPrefix): commonprefixcs with case 1.
pub fn string_common_prefix(h1: Option<&StzString>, h2: Option<&StzString>) -> Option<StzString> {
    string_common_prefix_cs(h1, h2, 1)
}

/// stzenginestringcommonsuffixcs (ring_StringCommonSuffixCS): a new string of the first text's longest suffix the two
/// share: case 1 compares BYTES from the end and moves the start forward to a codepoint's first byte; case 0 does so in
/// the folded texts and takes as many codepoints from the end of the first text. An empty string when either text is
/// empty; the null handle for no string or (case 0) a text with no case fold.
pub fn string_common_suffix_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> Option<StzString> {
    let s1 = h1?;
    let s2 = h2?;
    let b1 = s1.slice();
    let b2 = s2.slice();
    if b1.is_empty() || b2.is_empty() {
        return Some(StzString::new());
    }
    if case == 0 {
        let f1 = core::casefold_alloc(&b1)?;
        let f2 = core::casefold_alloc(&b2)?;
        let min_len = f1.len().min(f2.len());
        let mut i = 0;
        while i < min_len && f1[f1.len() - 1 - i] == f2[f2.len() - 1 - i] {
            i += 1;
        }
        let mut adj = f1.len() - i;
        while adj < f1.len() && f1[adj] & 0xC0 == 0x80 {
            adj += 1;
        }
        let mut cp_count = 0;
        let mut off = adj;
        while off < f1.len() {
            let Some(l) = core::utf8_seq_len(f1[off]) else { break };
            off += l;
            cp_count += 1;
        }
        let total_cps = core::utf8_codepoint_count(&b1);
        let start_cp = total_cps.saturating_sub(cp_count);
        let b1_off = lead_walk_bytes(&b1, start_cp);
        if b1_off < b1.len() {
            return Some(StzString::from_vec(b1[b1_off..].to_vec()));
        }
        return Some(StzString::new());
    }
    let min_len = b1.len().min(b2.len());
    let mut i = 0;
    while i < min_len && b1[b1.len() - 1 - i] == b2[b2.len() - 1 - i] {
        i += 1;
    }
    let mut adjusted_start = b1.len() - i;
    while adjusted_start < b1.len() && b1[adjusted_start] & 0xC0 == 0x80 {
        adjusted_start += 1;
    }
    Some(StzString::from_vec(b1[adjusted_start..].to_vec()))
}

/// stzenginestringcommonsuffix (ring_StringCommonSuffix): commonsuffixcs with case 1.
pub fn string_common_suffix(h1: Option<&StzString>, h2: Option<&StzString>) -> Option<StzString> {
    string_common_suffix_cs(h1, h2, 1)
}

/// The codepoints of a text for the case-0 set operations: each sequence whose lead byte announces a length that
/// fits, decoded without checks (decodeCodepoint), lowered by utf8proc; the walk ends at the first other byte.
fn lowered_steps(b: &[u8]) -> Vec<(usize, usize, i32)> {
    let mut out = Vec::new();
    let mut off = 0;
    while off < b.len() {
        let Some(cl) = lead_fits(b, off) else { break };
        out.push((off, cl, unicode::to_lower(decode_codepoint(b, off, cl))));
        off += cl;
    }
    out
}

/// stzenginestringcommoncharscs (ring_StringCommonCharsCS): a new string of the characters of the first text that
/// the second holds, each once, in the first text's order. Case 1 takes ASCII BYTES only (a codepoint of more than one
/// byte is never common); case 0 compares lowered CODEPOINTS and keeps each one's first spelling.
pub fn string_common_chars_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> Option<StzString> {
    let s1 = h1?;
    let s2 = h2?;
    let src1 = s1.slice();
    let src2 = s2.slice();
    let mut out: Vec<u8> = Vec::new();
    if case == 0 {
        let set2: HashSet<i32> = lowered_steps(&src2).into_iter().map(|(_, _, f)| f).collect();
        let mut seen: HashSet<i32> = HashSet::new();
        for (off, cl, folded) in lowered_steps(&src1) {
            if set2.contains(&folded) && seen.insert(folded) {
                out.extend_from_slice(&src1[off..off + cl]);
            }
        }
    } else {
        let mut seen_cs = [false; 256];
        let mut off = 0;
        while off < src1.len() {
            let Some(cp_len) = lead_fits(&src1, off) else { break };
            if cp_len == 1 {
                let c = src1[off];
                if !seen_cs[usize::from(c)] && src2.contains(&c) {
                    out.push(c);
                    seen_cs[usize::from(c)] = true;
                }
            }
            off += cp_len;
        }
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringcommonchars (ring_StringCommonChars): commoncharscs with case 1.
pub fn string_common_chars(h1: Option<&StzString>, h2: Option<&StzString>) -> Option<StzString> {
    string_common_chars_cs(h1, h2, 1)
}

/// stzenginestringlongestcommonprefixcs (ring_StringLongestCommonPrefixCS): case 1, the longest run of equal BYTES at
/// the start (it can end inside a codepoint); case 0 is commonprefixcs with case 0.
pub fn string_longest_common_prefix_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> Option<StzString> {
    let s1 = h1?;
    let s2 = h2?;
    if case == 0 {
        return string_common_prefix_cs(h1, h2, 0);
    }
    let src1 = s1.slice();
    let src2 = s2.slice();
    let min_len = src1.len().min(src2.len());
    let mut i = 0;
    while i < min_len && src1[i] == src2[i] {
        i += 1;
    }
    Some(StzString::from_vec(src1[..i].to_vec()))
}

/// stzenginestringlongestcommonprefix (ring_StringLongestCommonPrefix): longestcommonprefixcs with case 1.
pub fn string_longest_common_prefix(h1: Option<&StzString>, h2: Option<&StzString>) -> Option<StzString> {
    string_longest_common_prefix_cs(h1, h2, 1)
}

/// stzenginestringlongestcommonsuffixcs (ring_StringLongestCommonSuffixCS): case 1, the longest run of equal BYTES at
/// the end (it can start inside a codepoint); case 0 is commonsuffixcs with case 0.
pub fn string_longest_common_suffix_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> Option<StzString> {
    let s1 = h1?;
    let s2 = h2?;
    if case == 0 {
        return string_common_suffix_cs(h1, h2, 0);
    }
    let src1 = s1.slice();
    let src2 = s2.slice();
    let min_len = src1.len().min(src2.len());
    let mut i = 0;
    while i < min_len && src1[src1.len() - 1 - i] == src2[src2.len() - 1 - i] {
        i += 1;
    }
    Some(StzString::from_vec(src1[src1.len() - i..].to_vec()))
}

/// stzenginestringlongestcommonsuffix (ring_StringLongestCommonSuffix): longestcommonsuffixcs with case 1.
pub fn string_longest_common_suffix(h1: Option<&StzString>, h2: Option<&StzString>) -> Option<StzString> {
    string_longest_common_suffix_cs(h1, h2, 1)
}

/// stzenginestringhammingweight (ring_StringHammingWeight): the 1 bits of all the BYTES.
pub fn string_hamming_weight(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    let mut count: i32 = 0;
    for &byte in src.iter() {
        count += i32::try_from(byte.count_ones()).expect("a byte has at most 8 bits set");
    }
    count
}

/// stzenginestringcommonalitycs (ring_StringCommonalityCS): how many distinct characters of the second text the first
/// holds. Case 1 counts distinct BYTES; case 0 distinct lowered CODEPOINTS.
pub fn string_commonality_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> i32 {
    let Some(s) = h1 else { return 0 };
    let Some(o) = h2 else { return 0 };
    let src = s.slice();
    let oth = o.slice();
    let mut count: i32 = 0;
    if case == 0 {
        let set_src: HashSet<i32> = lowered_steps(&src).into_iter().map(|(_, _, f)| f).collect();
        let mut counted: HashSet<i32> = HashSet::new();
        for (_, _, folded) in lowered_steps(&oth) {
            if set_src.contains(&folded) && counted.insert(folded) {
                count += 1;
            }
        }
        return count;
    }
    let mut seen_src = [false; 256];
    for &c in src.iter() {
        seen_src[usize::from(c)] = true;
    }
    let mut seen_counted = [false; 256];
    for &c in oth.iter() {
        if seen_src[usize::from(c)] && !seen_counted[usize::from(c)] {
            count += 1;
            seen_counted[usize::from(c)] = true;
        }
    }
    count
}

/// stzenginestringcommonality (ring_StringCommonality): commonalitycs with case 1.
pub fn string_commonality(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    string_commonality_cs(h1, h2, 1)
}

/// stzenginestringdiffcharscs (ring_StringDiffCharsCS): a new string of the characters of the first text the second
/// does not hold, each once, in order. Case 1 works on BYTES (a codepoint of several bytes can be cut); case 0 on
/// lowered CODEPOINTS, keeping each one's first spelling.
pub fn string_diff_chars_cs(h1: Option<&StzString>, h2: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h1?;
    let o = h2?;
    let src = s.slice();
    let oth = o.slice();
    let mut out: Vec<u8> = Vec::new();
    if case == 0 {
        let in_oth: HashSet<i32> = lowered_steps(&oth).into_iter().map(|(_, _, f)| f).collect();
        let mut added: HashSet<i32> = HashSet::new();
        for (off, cl, folded) in lowered_steps(&src) {
            if !in_oth.contains(&folded) && added.insert(folded) {
                out.extend_from_slice(&src[off..off + cl]);
            }
        }
    } else {
        let mut in_other = [false; 256];
        for &c in oth.iter() {
            in_other[usize::from(c)] = true;
        }
        let mut added_cs = [false; 256];
        for &c in src.iter() {
            if !in_other[usize::from(c)] && !added_cs[usize::from(c)] {
                out.push(c);
                added_cs[usize::from(c)] = true;
            }
        }
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringdiffchars (ring_StringDiffChars): diffcharscs with case 1.
pub fn string_diff_chars(h1: Option<&StzString>, h2: Option<&StzString>) -> Option<StzString> {
    string_diff_chars_cs(h1, h2, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    fn text(r: Option<StzString>) -> String {
        String::from_utf8(r.expect("a string").to_vec()).expect("UTF-8")
    }

    #[test]
    fn the_zig_files_own_tests() {
        let (a, b) = (s("abc"), s("abd"));
        assert_eq!(string_compare(Some(&a), Some(&b)), -1);
        assert_eq!(string_compare(Some(&a), Some(&a)), 0);
        assert_eq!(string_prefix_count(Some(&s("ababab_rest")), b"ab"), 3);
        assert_eq!(string_suffix_count(Some(&s("rest_ababab")), b"ab"), 3);
        assert_eq!(text(string_common_prefix(Some(&s("hello world")), Some(&s("hello there")))), "hello ");
        assert_eq!(string_hamming_weight(Some(&s("A"))), 2);
        assert_eq!(string_commonality(Some(&s("abc")), Some(&s("bcd"))), 2);
        assert_eq!(string_compare_cs(Some(&s("Hello")), Some(&s("hello")), 0), 0);
        assert_ne!(string_compare_cs(Some(&s("Hello")), Some(&s("hello")), 1), 0);
        assert_eq!(string_prefix_count_cs(Some(&s("AbAbAb_rest")), b"ab", 0), 3);
        assert_eq!(string_prefix_count_cs(Some(&s("AbAbAb_rest")), b"ab", 1), 0);
        assert_eq!(string_commonality_cs(Some(&s("ABC")), Some(&s("bcd")), 0), 2);
        assert_eq!(string_commonality_cs(Some(&s("ABC")), Some(&s("bcd")), 1), 0);
    }

    #[test]
    fn case_insensitive_paths_and_empty_texts() {
        assert_eq!(string_compare_cs(Some(&s("")), Some(&s("")), 0), -2);
        assert!(string_common_prefix_cs(Some(&s("")), Some(&s("a")), 0).is_none());
        assert_eq!(text(string_common_suffix_cs(Some(&s("")), Some(&s("a")), 0)), "");
        assert_eq!(text(string_common_prefix_cs(Some(&s("STRASSE")), Some(&s("straße")), 0)), "STRASSE");
        assert_eq!(text(string_common_chars_cs(Some(&s("Hello")), Some(&s("WORLD")), 0)), "lo");
        assert_eq!(text(string_diff_chars_cs(Some(&s("Hello")), Some(&s("WORLD")), 0)), "He");
    }
}
