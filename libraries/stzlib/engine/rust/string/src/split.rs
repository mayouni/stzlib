//! Part D of STRING-SPLIT-01: the split functions of the string group, ported from `engine/src/string/split.zig` and
//! their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for function. A function named str_* is one
//! a list native of native.rs calls: it answers what the Zig function of that name answers.
//!
//! Units, as the Zig counts them: separators, partitions and lines are found in BYTES; a part, a line, a word, a
//! chunk and the two words swapped are numbered from 1; a chunk's size is in CODEPOINTS; words are UAX#29 words
//! (word_break.rs) except for `string_word_count` and `string_swap_words`, which cut at white space.
//!
//! Differences from the Zig, each in part D's report:
//! * `string_swap_words` keeps every word: the Zig reads at most 256 words into fixed arrays and drops the rest from
//!   its answer;
//! * `string_sort_lines_cs`, `string_unique_lines_cs` and `string_unique_null_items_cs` with case 0 compare an item
//!   that cannot be case-folded as its own bytes, as the Zig compares it -- the Zig then frees that item's bytes as if
//!   it had made them (an invalid free, which stops the host, for any item but an empty one); here nothing is freed.

use crate::core::{INDEX_BASE, StzStrListResult, StzString, casefold_alloc, ci_match, decode_codepoint, str_from, str_new, utf8_seq_len};
use crate::unicode;
use crate::word_break::{self, SentenceIter, Span, WordIter};
use std::collections::HashSet;

/// The window of `hay` at `pos` as long as `d` matches it: exactly, or case-folded for case 0.
fn matches_at(hay: &[u8], pos: usize, d: &[u8], case: i32) -> bool {
    let w = &hay[pos..pos + d.len()];
    if case == 0 { ci_match(w, d) } else { w == d }
}

/// A count of the Zig's c_int, from a usize.
fn count_i32(n: usize) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

// ---- split by separator --------------------------------------------------------------------------------------------------

/// stzenginestringsplitallcs (ring_StringSplitAllCS): every part in one pass; the whole text for an empty separator;
/// an empty list for no string.
pub fn string_split_all_cs(h: Option<&StzString>, sep: &[u8], cs: i32) -> Option<StzStrListResult> {
    let mut r = StzStrListResult::new();
    if let Some(s) = h {
        let hay = s.slice();
        if sep.is_empty() {
            r.push(&hay);
            return Some(r);
        }
        let mut start: usize = 0;
        let mut pos: usize = 0;
        while pos + sep.len() <= hay.len() {
            if matches_at(&hay, pos, sep, cs) {
                r.push(&hay[start..pos]);
                pos += sep.len();
                start = pos;
            } else {
                pos += 1;
            }
        }
        r.push(&hay[start..]);
    }
    Some(r)
}

/// stzenginestringsplitcount (ring_StringSplitCount)
pub fn string_split_count(h: Option<&StzString>, s: &[u8]) -> i32 {
    string_split_count_cs(h, s, 1)
}

/// stzenginestringsplitget (ring_StringSplitGet)
pub fn string_split_get(h: Option<&StzString>, s: &[u8], idx: i32) -> Option<StzString> {
    string_split_get_cs(h, s, idx, 1)
}

/// stzenginestringsplitcountcs (ring_StringSplitCountCS): the separators found plus one; 1 for an empty separator; 0
/// for no string.
pub fn string_split_count_cs(h: Option<&StzString>, s: &[u8], case: i32) -> i32 {
    let Some(st) = h else { return 0 };
    if s.is_empty() {
        return 1;
    }
    let hay = st.slice();
    let mut count: i32 = 1;
    let mut pos: usize = 0;
    while pos + s.len() <= hay.len() {
        if matches_at(&hay, pos, s, case) {
            count = count.saturating_add(1);
            pos += s.len();
        } else {
            pos += 1;
        }
    }
    count
}

/// stzenginestringsplitgetcs (ring_StringSplitGetCS): part `idx` (from 1), its bytes as they are; the null handle
/// for an empty separator, an index below 1 or past the last part.
pub fn string_split_get_cs(h: Option<&StzString>, s: &[u8], idx: i32, case: i32) -> Option<StzString> {
    let st = h?;
    if s.is_empty() || idx < 1 {
        return None;
    }
    let hay = st.slice();
    let target = usize::try_from(idx - 1).ok()?;
    let mut part: usize = 0;
    let mut start: usize = 0;
    let mut pos: usize = 0;
    while pos + s.len() <= hay.len() {
        if matches_at(&hay, pos, s, case) {
            if part == target {
                return Some(StzString::from_vec(hay[start..pos].to_vec()));
            }
            part += 1;
            pos += s.len();
            start = pos;
        } else {
            pos += 1;
        }
    }
    if part == target {
        return Some(StzString::from_vec(hay[start..].to_vec()));
    }
    None
}

// ---- lines ---------------------------------------------------------------------------------------------------------------

/// The LF count plus one; 0 for an empty text or no string.
fn lf_lines(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let hay = s.slice();
    if hay.is_empty() {
        return 0;
    }
    count_i32(hay.iter().filter(|&&b| b == b'\n').count()).saturating_add(1)
}

/// stzenginestringlinescount (ring_StringLinesCount): lines cut at LF only.
pub fn string_lines_count(h: Option<&StzString>) -> i32 {
    lf_lines(h)
}

/// stzenginestringcountlines (ring_StringCountLines): the same count, the Zig's export variant.
pub fn string_count_lines(h: Option<&StzString>) -> i32 {
    lf_lines(h)
}

/// stzenginestringlinessplitcount (ring_StringLinesSplitCount): lines cut at CR, LF or CRLF.
pub fn string_lines_split_count(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    if bytes.is_empty() {
        return 0;
    }
    let mut count: i32 = 1;
    let mut i: usize = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            count = count.saturating_add(1);
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 1;
            }
        } else if bytes[i] == b'\n' {
            count = count.saturating_add(1);
        }
        i += 1;
    }
    count
}

/// stzenginestringlineat (ring_StringLineAt): line `idx` (from 1), cut at CR, LF or CRLF; the null handle past the
/// last line.
pub fn string_line_at(h: Option<&StzString>, idx: i32) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    if i64::from(idx) < INDEX_BASE {
        return None;
    }
    let target = usize::try_from(i64::from(idx) - INDEX_BASE).ok()?;
    let mut line_num: usize = 0;
    let mut line_start: usize = 0;
    let mut i: usize = 0;
    while i <= bytes.len() {
        let at_end = i == bytes.len();
        let is_cr = !at_end && bytes[i] == b'\r';
        let is_lf = !at_end && bytes[i] == b'\n';
        if is_cr || is_lf || at_end {
            if line_num == target {
                return str_from(&bytes[line_start..i]);
            }
            line_num += 1;
            if is_cr && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 1;
            }
            line_start = i + 1;
            if at_end {
                break;
            }
        }
        i += 1;
    }
    None
}

/// The lines of a text cut at CR, LF or CRLF, the last one kept even when empty.
fn lines_of(bytes: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut line_start: usize = 0;
    let mut i: usize = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            lines.push(&bytes[line_start..i]);
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 1;
            }
            line_start = i + 1;
        } else if bytes[i] == b'\n' {
            lines.push(&bytes[line_start..i]);
            line_start = i + 1;
        }
        i += 1;
    }
    if line_start <= bytes.len() {
        lines.push(&bytes[line_start..]);
    }
    lines
}

/// The items of a NUL-packed text, the last one kept even when empty.
fn null_items_of(src: &[u8]) -> Vec<&[u8]> {
    src.split(|&b| b == 0).collect()
}

/// These items joined by `sep`, as a new string (the bytes as they are).
fn joined(items: &[&[u8]], sep: u8) -> StzString {
    let mut out: Vec<u8> = Vec::new();
    for (k, it) in items.iter().enumerate() {
        if k > 0 {
            out.push(sep);
        }
        out.extend_from_slice(it);
    }
    StzString::from_vec(out)
}

/// The items in order: by their bytes for a case not 0; by their case fold for case 0 (an item that does not fold
/// by its own bytes), keeping the order of equal keys.
fn sorted<'a>(items: &[&'a [u8]], case: i32) -> Vec<&'a [u8]> {
    let mut out: Vec<&[u8]> = items.to_vec();
    if case == 0 {
        let keys: Vec<Vec<u8>> = items.iter().map(|it| casefold_alloc(it).unwrap_or_else(|| it.to_vec())).collect();
        let mut indices: Vec<usize> = (0..items.len()).collect();
        indices.sort_by(|&a, &b| keys[a].cmp(&keys[b]));
        out = indices.iter().map(|&k| items[k]).collect();
    } else {
        out.sort();
    }
    out
}

/// The items with their repeats left out, in first-seen order: compared by their bytes for a case not 0, by their
/// case fold for case 0 (an item that does not fold by its own bytes).
fn unique<'a>(items: &[&'a [u8]], case: i32) -> Vec<&'a [u8]> {
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut out: Vec<&[u8]> = Vec::new();
    for it in items {
        let key = if case == 0 { casefold_alloc(it).unwrap_or_else(|| it.to_vec()) } else { it.to_vec() };
        if seen.insert(key) {
            out.push(it);
        }
    }
    out
}

/// stzenginestringsortlinescs (ring_StringSortLinesCS): the lines in order, joined by LF.
pub fn string_sort_lines_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    if bytes.is_empty() {
        return str_new();
    }
    let lines = lines_of(&bytes);
    Some(joined(&sorted(&lines, case), b'\n'))
}

/// stzenginestringsortlines (ring_StringSortLines): by their bytes.
pub fn string_sort_lines(h: Option<&StzString>) -> Option<StzString> {
    string_sort_lines_cs(h, 1)
}

/// stzenginestringuniquelinescs (ring_StringUniqueLinesCS): the lines without repeats, the first spelling kept,
/// joined by LF.
pub fn string_unique_lines_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    if bytes.is_empty() {
        return str_new();
    }
    let lines = lines_of(&bytes);
    Some(joined(&unique(&lines, case), b'\n'))
}

/// stzenginestringuniquelines (ring_StringUniqueLines): compared by their bytes.
pub fn string_unique_lines(h: Option<&StzString>) -> Option<StzString> {
    string_unique_lines_cs(h, 1)
}

/// stzenginestringreverselines (ring_StringReverseLines): the lines last first, joined by LF.
pub fn string_reverse_lines(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    if bytes.is_empty() {
        return str_new();
    }
    let mut lines = lines_of(&bytes);
    lines.reverse();
    Some(joined(&lines, b'\n'))
}

// ---- NUL-packed items ----------------------------------------------------------------------------------------------------

/// stzenginestringsortnullitemscs (ring_StringSortNullItemsCS): the NUL-packed items in order, packed again.
pub fn string_sort_null_items_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let items = null_items_of(&src);
    Some(joined(&sorted(&items, case), 0))
}

/// stzenginestringsortnullitems (ring_StringSortNullItems): by their bytes.
pub fn string_sort_null_items(h: Option<&StzString>) -> Option<StzString> {
    string_sort_null_items_cs(h, 1)
}

/// stzenginestringuniquenullitemscs (ring_StringUniqueNullItemsCS): the NUL-packed items without repeats.
pub fn string_unique_null_items_cs(h: Option<&StzString>, case: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_new();
    }
    let items = null_items_of(&src);
    Some(joined(&unique(&items, case), 0))
}

/// stzenginestringuniquenullitems (ring_StringUniqueNullItems): compared by their bytes.
pub fn string_unique_null_items(h: Option<&StzString>) -> Option<StzString> {
    string_unique_null_items_cs(h, 1)
}

// ---- words ---------------------------------------------------------------------------------------------------------------

/// stzenginestringwordcount (ring_StringWordCount): the runs of codepoints that are not white space (Unicode).
pub fn string_word_count(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let bytes = s.slice();
    let mut count: i32 = 0;
    let mut in_word = false;
    let mut i: usize = 0;
    while i < bytes.len() {
        let cp_len = utf8_seq_len(bytes[i]).unwrap_or(1);
        let space = unicode::is_space(decode_codepoint(&bytes, i, cp_len)) != 0;
        if !space && !in_word {
            count = count.saturating_add(1);
            in_word = true;
        } else if space {
            in_word = false;
        }
        i += cp_len;
    }
    count
}

/// stzenginestringcountwords (ring_StringCountWords): the UAX#29 words.
pub fn string_count_words(h: Option<&StzString>) -> i32 {
    h.map_or(0, |s| count_i32(word_break::count_words(&s.slice())))
}

/// The UAX#29 word `n` (from 0) of a text.
fn nth_span(src: &[u8], n: usize) -> Option<Span> {
    WordIter::new(src).nth(n)
}

/// stzenginestringwordat (ring_StringWordAt): word `idx` (from 1); the null handle out of range.
pub fn string_word_at(h: Option<&StzString>, idx: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if i64::from(idx) < INDEX_BASE {
        return None;
    }
    let target = usize::try_from(i64::from(idx) - INDEX_BASE).ok()?;
    let sp = nth_span(&src, target)?;
    str_from(&src[sp.start..sp.end])
}

/// stzenginestringnthword (ring_StringNthWord): word `n` (from 1); an empty string out of range.
pub fn string_nth_word(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let src = s.slice();
    if i64::from(n) < INDEX_BASE {
        return str_new();
    }
    let Ok(target) = usize::try_from(i64::from(n) - INDEX_BASE) else { return str_new() };
    match nth_span(&src, target) {
        Some(sp) => str_from(&src[sp.start..sp.end]),
        None => str_new(),
    }
}

/// stzenginestringfirstword (ring_StringFirstWord): the first UAX#29 word; empty for none.
pub fn string_first_word(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let out = WordIter::new(&src).next().map_or_else(Vec::new, |sp| src[sp.start..sp.end].to_vec());
    Some(StzString::from_vec(out))
}

/// stzenginestringlastword (ring_StringLastWord): the last UAX#29 word; empty for none.
pub fn string_last_word(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let out = WordIter::new(&src).last().map_or_else(Vec::new, |sp| src[sp.start..sp.end].to_vec());
    Some(StzString::from_vec(out))
}

/// These spans of `src`, NUL-delimited (a NUL between two, none after the last).
fn packed(src: &[u8], spans: impl Iterator<Item = Span>) -> StzString {
    let mut out: Vec<u8> = Vec::new();
    let mut first = true;
    for sp in spans {
        if !first {
            out.push(0);
        }
        out.extend_from_slice(&src[sp.start..sp.end]);
        first = false;
    }
    StzString::from_vec(out)
}

/// `str_words_split`, which the list native stzenginestringwordssplitlist calls: the UAX#29 words, NUL-delimited.
pub fn str_words_split(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    Some(packed(&src, WordIter::new(&src)))
}

/// stzenginestringwordssplit (ring_StringWordsSplit): the same, as a string.
pub fn string_words_split(h: Option<&StzString>) -> Option<StzString> {
    str_words_split(h)
}

/// `str_search_tokens`, which the list native stzenginestringsearchtokenslist calls: the words, an ideograph run as
/// overlapping pairs, NUL-delimited.
pub fn str_search_tokens(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    Some(packed(&src, WordIter::new_bigram(&src)))
}

/// stzenginestringsearchtokens (ring_StringSearchTokens): the same, as a string.
pub fn string_search_tokens(h: Option<&StzString>) -> Option<StzString> {
    str_search_tokens(h)
}

/// White space as the sentence trim knows it: space, tab, LF, CR.
fn is_trim_space(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

/// `str_sentences`, which the list native stzenginestringsentenceslist calls: the UAX#29 sentences, each trimmed of
/// space, tab, LF and CR, the empty ones left out, NUL-delimited.
pub fn str_sentences(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let trimmed = SentenceIter::new(&src).filter_map(|sp| {
        let mut a = sp.start;
        let mut b = sp.end;
        while a < b && is_trim_space(src[a]) {
            a += 1;
        }
        while b > a && is_trim_space(src[b - 1]) {
            b -= 1;
        }
        if b <= a { None } else { Some(Span { start: a, end: b }) }
    });
    Some(packed(&src, trimmed))
}

/// stzenginestringswapwords (ring_StringSwapWords): words `idx1` and `idx2` (from 1, cut at spaces) exchanged, the
/// words joined by one space; the text as it is when either is past the last word, empty for one below 1.
pub fn string_swap_words(h: Option<&StzString>, idx1: i32, idx2: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if i64::from(idx1) < INDEX_BASE || i64::from(idx2) < INDEX_BASE {
        return str_new();
    }
    let (Ok(pos1), Ok(pos2)) = (usize::try_from(i64::from(idx1) - INDEX_BASE), usize::try_from(i64::from(idx2) - INDEX_BASE)) else {
        return str_new();
    };
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut i: usize = 0;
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
    if pos1 >= words.len() || pos2 >= words.len() {
        return Some(StzString::from_vec(src.to_vec()));
    }
    let mut out: Vec<u8> = Vec::new();
    for k in 0..words.len() {
        if k > 0 {
            out.push(b' ');
        }
        let w = if k == pos1 {
            pos2
        } else if k == pos2 {
            pos1
        } else {
            k
        };
        out.extend_from_slice(&src[words[w].0..words[w].1]);
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringsentencecount (ring_StringSentenceCount): the bytes `.`, `!` and `?`.
pub fn string_sentence_count(h: Option<&StzString>) -> i32 {
    h.map_or(0, |s| count_i32(s.slice().iter().filter(|&&c| c == b'.' || c == b'!' || c == b'?').count()))
}

// ---- partition -----------------------------------------------------------------------------------------------------------

/// The first occurrence of `needle` (exact, or case-folded window by window for case 0), as a byte offset.
fn find_first_cs(hay: &[u8], needle: &[u8], case: i32) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).find(|&pos| matches_at(hay, pos, needle, case))
}

/// The last occurrence of `needle`, as a byte offset.
fn find_last_cs(hay: &[u8], needle: &[u8], case: i32) -> Option<usize> {
    if needle.is_empty() || needle.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - needle.len()).rev().find(|&pos| matches_at(hay, pos, needle, case))
}

/// stzenginestringpartitioncs (ring_StringPartitionCS): what comes before the first separator; the whole text when
/// there is none or the separator is empty.
pub fn string_partition_cs(h: Option<&StzString>, s: &[u8], case: i32) -> Option<StzString> {
    let Some(st) = h else { return str_new() };
    let src = st.slice();
    if s.is_empty() {
        return str_from(&src);
    }
    match find_first_cs(&src, s, case) {
        Some(pos) => str_from(&src[..pos]),
        None => str_from(&src),
    }
}

/// stzenginestringpartition (ring_StringPartition)
pub fn string_partition(h: Option<&StzString>, sep: &[u8]) -> Option<StzString> {
    string_partition_cs(h, sep, 1)
}

/// stzenginestringpartitionaftercs (ring_StringPartitionAfterCS): what comes after the first separator; empty when
/// there is none or the separator is empty.
pub fn string_partition_after_cs(h: Option<&StzString>, s: &[u8], case: i32) -> Option<StzString> {
    let Some(st) = h else { return str_new() };
    let src = st.slice();
    if s.is_empty() {
        return str_new();
    }
    match find_first_cs(&src, s, case) {
        Some(pos) => str_from(&src[pos + s.len()..]),
        None => str_new(),
    }
}

/// stzenginestringpartitionafter (ring_StringPartitionAfter)
pub fn string_partition_after(h: Option<&StzString>, sep: &[u8]) -> Option<StzString> {
    string_partition_after_cs(h, sep, 1)
}

/// stzenginestringrpartitioncs (ring_StringRpartitionCS): what comes before the last separator; empty when there is
/// none or the separator is empty.
pub fn string_rpartition_cs(h: Option<&StzString>, s: &[u8], case: i32) -> Option<StzString> {
    let Some(st) = h else { return str_new() };
    let src = st.slice();
    if s.is_empty() {
        return str_new();
    }
    match find_last_cs(&src, s, case) {
        Some(pos) => str_from(&src[..pos]),
        None => str_new(),
    }
}

/// stzenginestringrpartition (ring_StringRpartition)
pub fn string_rpartition(h: Option<&StzString>, sep: &[u8]) -> Option<StzString> {
    string_rpartition_cs(h, sep, 1)
}

/// stzenginestringrpartitionaftercs (ring_StringRpartitionAfterCS): what comes after the last separator; the whole
/// text when there is none or the separator is empty.
pub fn string_rpartition_after_cs(h: Option<&StzString>, s: &[u8], case: i32) -> Option<StzString> {
    let Some(st) = h else { return str_new() };
    let src = st.slice();
    if s.is_empty() {
        return str_from(&src);
    }
    match find_last_cs(&src, s, case) {
        Some(pos) => str_from(&src[pos + s.len()..]),
        None => str_from(&src),
    }
}

/// stzenginestringrpartitionafter (ring_StringRpartitionAfter)
pub fn string_rpartition_after(h: Option<&StzString>, sep: &[u8]) -> Option<StzString> {
    string_rpartition_after_cs(h, sep, 1)
}

// ---- chunk, chars --------------------------------------------------------------------------------------------------------

/// stzenginestringchunk (ring_StringChunk): chunk `n` (from 1) of `size` codepoints, the last one shorter; the null
/// handle out of range.
pub fn string_chunk(h: Option<&StzString>, size: i32, n: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() || size <= 0 || i64::from(n) < INDEX_BASE {
        return None;
    }
    let sz = usize::try_from(size).ok()?;
    let idx = usize::try_from(i64::from(n) - INDEX_BASE).ok()?;
    let skip_cps = idx.checked_mul(sz)?;
    let mut off: usize = 0;
    let mut cp_idx: usize = 0;
    while cp_idx < skip_cps && off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        off += cp_len;
        cp_idx += 1;
    }
    if cp_idx != skip_cps || off >= src.len() {
        return None;
    }
    let start = off;
    let mut count: usize = 0;
    while count < sz && off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        off += cp_len;
        count += 1;
    }
    if count == 0 {
        return None;
    }
    str_from(&src[start..off])
}

/// stzenginestringcharssplit (ring_StringCharsSplit): one item per codepoint (cut by each lead byte's announced
/// length), NUL-delimited.
pub fn string_chars_split(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let mut i: usize = 0;
    let mut first = true;
    while i < src.len() {
        let end = (i + utf8_seq_len(src[i]).unwrap_or(1)).min(src.len());
        if !first {
            out.push(0);
        }
        out.extend_from_slice(&src[i..end]);
        first = false;
        i = end;
    }
    Some(StzString::from_vec(out))
}
