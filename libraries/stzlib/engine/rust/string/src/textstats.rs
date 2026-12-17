//! Part H of STRING-SPLIT-01: the text statistics of the string group -- n-grams, extraction, numeric aggregates,
//! sentence-length extremes, word, codepoint and word n-gram frequencies, the streaming word counter, cosine
//! similarity, collocations (PMI), TF-IDF keywords and four small transforms -- ported from
//! `engine/src/string/textstats.zig` and their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for
//! function.
//!
//! Units, as the Zig counts them: `string_ngram` takes a size in CODEPOINTS and an n-gram counted from 1;
//! `string_ngram_count` and `string_char_ngrams` count CODEPOINTS (a lead byte's announced length); `string_word_ngrams`
//! cuts words at space, tab, CR and LF and keeps the bytes between a gram's words as they are; the frequencies,
//! `string_count_word_cs`, `string_extract_words`, cosine similarity, collocations and TF-IDF use the UAX#29 words of
//! word_break.rs; `string_char_freq` counts codepoints; `string_mask_email`, the extractions and the transforms work on
//! BYTES. A case argument of 0 compares case-folded (ASCII lower case for an ASCII text, utf8proc's fold otherwise).
//!
//! Differences from the Zig, each in part H's report:
//! * `string_char_ngrams` answers every n-gram: the Zig reads at most 4096 codepoint offsets into a fixed array, drops
//!   the n-grams that start later, and lets its last n-gram run to the end of the text;
//! * `string_word_ngrams` answers every word n-gram: the Zig reads at most 1024 words into fixed arrays and drops the
//!   rest;
//! * `string_collocations` and `string_tfidf_keywords` order EQUAL scores by first appearance; the Zig orders them as
//!   its hash map happens to lay them out, through an unstable sort -- an order no caller can predict;
//! * `string_cosine_similarity` sums its terms in first-appearance order, the Zig in hash-map order; every term is a
//!   whole number (a count, or a product of two), so below 2^53 the sums are exact and equal in any order.
//!
//! The Zig's stack buffers that only spare an allocation (256 bytes to fold a word, 512 to build a bigram's key, 1 to
//! fold an ASCII codepoint) change no answer: a longer word or key takes the Zig's other path, which answers the same.

use crate::core::{
    INDEX_BASE, StzStrListResult, StzString, StzWordFreqResult, ascii_lower, casefold_alloc, ci_match, is_all_ascii,
    split_nul, str_from, str_new, utf8_seq_len,
};
use crate::word_break::{self, SentenceIter, WordIter};
use std::borrow::Borrow;
use std::cell::RefCell;
use std::cmp::{Ordering, Reverse};
use std::collections::{HashMap, HashSet};
use stz_zmath::ZigMath;

/// A count the Zig answers as a c_int (its @intCast stops the host past 2^31 - 1; refused here).
fn c_int_of(n: usize) -> i32 {
    i32::try_from(n).expect("a count past the largest c_int")
}

/// A positive c_int as a size.
fn size_of(n: i32) -> usize {
    usize::try_from(n).expect("a positive c_int")
}

/// The words of a text as UAX#29 spans (word_break.rs), as slices of it.
fn words_of(src: &[u8]) -> Vec<&[u8]> {
    WordIter::new(src).map(|sp| &src[sp.start..sp.end]).collect()
}

// ---- n-grams ----------------------------------------------------------------------------------------------------------

/// stzenginestringngram (ring_StringNgram): the n-th n-gram of `size` CODEPOINTS, n counted from 1; the null handle 0
/// for no string, an empty one, a size below 1, an n below 1, or an n-gram past the end (or cut by a byte that starts
/// no UTF-8 sequence).
pub fn string_ngram(h: Option<&StzString>, size: i32, n: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() || size <= 0 || i64::from(n) < INDEX_BASE {
        return None;
    }
    let sz = size_of(size);
    let idx = usize::try_from(i64::from(n) - INDEX_BASE).expect("n is at least the base");

    let mut off: usize = 0;
    let mut cp_idx: usize = 0;
    while cp_idx < idx && off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        off += cp_len;
        cp_idx += 1;
    }
    if cp_idx != idx {
        return None;
    }

    let start_off = off;
    let mut count: usize = 0;
    while count < sz && off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        off += cp_len;
        count += 1;
    }
    if count != sz {
        return None;
    }
    str_from(&src[start_off..off])
}

/// stzenginestringngramcount (ring_StringNgramCount): how many n-grams of `size` CODEPOINTS the string holds; 0 for no
/// string, an empty one or a size below 1. The count stops at a byte that starts no UTF-8 sequence.
pub fn string_ngram_count(h: Option<&StzString>, size: i32) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() || size <= 0 {
        return 0;
    }
    let sz = size_of(size);

    let mut cp_count: usize = 0;
    let mut off: usize = 0;
    while off < src.len() {
        let Some(cp_len) = utf8_seq_len(src[off]) else { break };
        if off + cp_len > src.len() {
            break;
        }
        cp_count += 1;
        off += cp_len;
    }
    if cp_count < sz {
        return 0;
    }
    c_int_of(cp_count - sz + 1)
}

/// stzenginestringcharngrams (ring_StringCharNgrams): every n-gram of n CODEPOINTS, joined by "|"; an empty string for
/// an n below 1 or a text shorter than n; the null handle 0 for no string. Every n-gram, however long the text (the
/// Zig stops reading at 4096 codepoints).
pub fn string_char_ngrams(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    if n < 1 {
        return Some(StzString::from_vec(out));
    }
    let ng = size_of(n);

    let mut offsets: Vec<usize> = Vec::new();
    let mut pos: usize = 0;
    while pos < src.len() {
        offsets.push(pos);
        pos += utf8_seq_len(src[pos]).unwrap_or(1);
    }
    let num_cps = offsets.len();
    if num_cps < ng {
        return Some(StzString::from_vec(out));
    }

    let mut first = true;
    let mut i: usize = 0;
    while i + ng <= num_cps {
        if !first {
            out.push(b'|');
        }
        let start_off = offsets[i];
        let end = if i + ng < num_cps { offsets[i + ng] } else { src.len() };
        out.extend_from_slice(&src[start_off..end]);
        first = false;
        i += 1;
    }
    Some(StzString::from_vec(out))
}

fn is_ngram_space(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

/// stzenginestringwordngrams (ring_StringWordNgrams): every n-gram of n words (words cut at space, tab, CR and LF; a
/// gram is the text from its first word's start to its last word's end), joined by "|"; an empty string for an n below
/// 1 or fewer words than n; the null handle 0 for no string. Every word, however many (the Zig reads at most 1024).
pub fn string_word_ngrams(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    if n < 1 {
        return Some(StzString::from_vec(out));
    }
    let ng = size_of(n);

    let mut word_starts: Vec<usize> = Vec::new();
    let mut word_ends: Vec<usize> = Vec::new();
    let mut i: usize = 0;
    while i < src.len() {
        while i < src.len() && is_ngram_space(src[i]) {
            i += 1;
        }
        if i >= src.len() {
            break;
        }
        word_starts.push(i);
        while i < src.len() && !is_ngram_space(src[i]) {
            i += 1;
        }
        word_ends.push(i);
    }
    let num_words = word_starts.len();
    if num_words < ng {
        return Some(StzString::from_vec(out));
    }

    let mut first = true;
    i = 0;
    while i + ng <= num_words {
        if !first {
            out.push(b'|');
        }
        out.extend_from_slice(&src[word_starts[i]..word_ends[i + ng - 1]]);
        first = false;
        i += 1;
    }
    Some(StzString::from_vec(out))
}

// ---- extraction -------------------------------------------------------------------------------------------------------

/// stzenginestringextractnumbers (ring_StringExtractNumbers): every run that starts with an ASCII digit and goes on
/// through digits and dots, joined by a space; the null handle 0 for no string.
pub fn string_extract_numbers(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let mut pos: usize = 0;
    let mut first = true;
    while pos < src.len() {
        if src[pos].is_ascii_digit() {
            let start_off = pos;
            while pos < src.len() && (src[pos].is_ascii_digit() || src[pos] == b'.') {
                pos += 1;
            }
            if !first {
                out.push(b' ');
            }
            out.extend_from_slice(&src[start_off..pos]);
            first = false;
        } else {
            pos += 1;
        }
    }
    Some(StzString::from_vec(out))
}

fn is_local_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'.' || c == b'_' || c == b'-' || c == b'+'
}

fn is_domain_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'.' || c == b'-'
}

/// stzenginestringextractemails (ring_StringExtractEmails): every address -- a local part of letters, digits and . _ -
/// + before an @, a domain of letters, digits, . and - after it that holds a dot -- joined by a space; the null handle
/// 0 for no string.
pub fn string_extract_emails(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let mut pos: usize = 0;
    let mut first = true;
    while pos < src.len() {
        if src[pos] == b'@' && pos > 0 {
            let mut local_start = pos;
            while local_start > 0 && is_local_byte(src[local_start - 1]) {
                local_start -= 1;
            }
            let mut domain_end = pos + 1;
            let mut has_dot = false;
            while domain_end < src.len() && is_domain_byte(src[domain_end]) {
                if src[domain_end] == b'.' {
                    has_dot = true;
                }
                domain_end += 1;
            }
            if local_start < pos && domain_end > pos + 1 && has_dot {
                if !first {
                    out.push(b' ');
                }
                out.extend_from_slice(&src[local_start..domain_end]);
                first = false;
                pos = domain_end;
            } else {
                pos += 1;
            }
        } else {
            pos += 1;
        }
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringextractwords (ring_StringExtractWords): the UAX#29 words, joined by a space; the null handle 0 for no
/// string.
pub fn string_extract_words(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let mut first = true;
    for sp in WordIter::new(&src) {
        if !first {
            out.push(b' ');
        }
        out.extend_from_slice(&src[sp.start..sp.end]);
        first = false;
    }
    Some(StzString::from_vec(out))
}

// ---- word, codepoint and n-gram frequencies ----------------------------------------------------------------------------

/// One counted key: the first spelling seen, its count, and the order in which it was first seen.
struct FreqEntry {
    rep: Vec<u8>,
    count: i64,
    order: usize,
}

/// key (case-folded for case 0, else the spelling itself) -> its entry
type FreqMap = HashMap<Vec<u8>, FreqEntry>;

/// Counts `probe` once more; a new key keeps `rep`, its first spelling, and the next order (the Zig's probe-first
/// insert).
fn bump(map: &mut FreqMap, order: &mut usize, probe: &[u8], rep: &[u8]) {
    if let Some(e) = map.get_mut(probe) {
        e.count += 1;
        return;
    }
    map.insert(probe.to_vec(), FreqEntry { rep: rep.to_vec(), count: 1, order: *order });
    *order += 1;
}

/// The Zig's stack buffer for an ASCII fold: a longer word is folded by utf8proc instead, which answers the same.
const FOLD_BUF: usize = 256;

/// The Zig's asciiFoldInto: the word in ASCII lower case, into `buf`, when it is all ASCII and fits the buffer.
fn ascii_fold_into(word: &[u8], buf: &mut Vec<u8>) -> bool {
    if word.len() > FOLD_BUF {
        return false;
    }
    buf.clear();
    for &ch in word {
        if ch >= 0x80 {
            return false;
        }
        buf.push(ascii_lower(ch));
    }
    true
}

/// The Zig's accumulateWords: counts the UAX#29 words of `src` into `map` and answers how many words it saw. Case 0
/// keys a word by its fold (ASCII lower case, else utf8proc's fold, else its own bytes when utf8proc refuses it).
fn accumulate_words(map: &mut FreqMap, order: &mut usize, src: &[u8], cs: i32) -> u64 {
    let mut total: u64 = 0;
    let mut foldbuf: Vec<u8> = Vec::with_capacity(FOLD_BUF);
    for sp in WordIter::new(src) {
        let word = &src[sp.start..sp.end];
        total += 1;
        if cs == 0 {
            if ascii_fold_into(word, &mut foldbuf) {
                bump(map, order, &foldbuf, word);
            } else if let Some(f) = casefold_alloc(word) {
                bump(map, order, &f, word);
            } else {
                bump(map, order, word, word);
            }
        } else {
            bump(map, order, word, word);
        }
    }
    total
}

/// The Zig's two orders: first appearance for a top of 0 or less, else the highest count first, ties in first
/// appearance. Each order is total (no two entries share an order), so any sort gives the Zig's answer.
fn sort_ranked<E: Borrow<FreqEntry>>(entries: &mut [E], n_top: i32) {
    if n_top <= 0 {
        entries.sort_unstable_by_key(|e| e.borrow().order);
    } else {
        entries.sort_unstable_by_key(|e| (Reverse(e.borrow().count), e.borrow().order));
    }
}

/// How many ranked entries a top keeps: all for 0 or less, else at most the top.
fn keep_of(n_top: i32, len: usize) -> usize {
    if n_top <= 0 { len } else { size_of(n_top).min(len) }
}

/// The Zig's finalizeFreq: the map ranked, cut to the top, as a word-frequency result.
fn finalize_freq(map: FreqMap, n_top: i32) -> StzWordFreqResult {
    let mut entries: Vec<FreqEntry> = map.into_values().collect();
    sort_ranked(&mut entries, n_top);
    let keep = keep_of(n_top, entries.len());
    let mut r = StzWordFreqResult::new();
    for e in entries.into_iter().take(keep) {
        r.words.push(e.rep);
        r.counts.push(e.count);
    }
    r
}

/// The Zig's snapshotFreq: as finalize_freq, the map left as it is.
fn snapshot_freq(map: &FreqMap, n_top: i32) -> StzWordFreqResult {
    let mut entries: Vec<&FreqEntry> = map.values().collect();
    sort_ranked(&mut entries, n_top);
    let keep = keep_of(n_top, entries.len());
    let mut r = StzWordFreqResult::new();
    for e in entries.into_iter().take(keep) {
        r.words.push(e.rep.clone());
        r.counts.push(e.count);
    }
    r
}

/// stzenginestringwordfreq (ring_StringWordFreq): the UAX#29 words and their counts -- all of them in first-appearance
/// order for a top of 0 or less, else the top most frequent, ties in first-appearance order. Each word is the first
/// spelling seen. Case 0 counts case-folded. An empty result for no string.
pub fn string_word_freq(h: Option<&StzString>, cs: i32, n_top: i32) -> Option<StzWordFreqResult> {
    let Some(s) = h else { return Some(StzWordFreqResult::new()) };
    let src = s.slice();
    let mut map = FreqMap::new();
    let mut order: usize = 0;
    accumulate_words(&mut map, &mut order, &src, cs);
    Some(finalize_freq(map, n_top))
}

/// What a word stream holds: the counts, the next first-appearance order, the case rule, and every word fed.
struct StreamState {
    map: FreqMap,
    order: usize,
    cs: i32,
    total: u64,
}

/// A word stream (textstats.zig's StzWordStream): chunks fed one after another, each counted as word_freq counts a
/// text (a word cut between two chunks is two words); its counts read at any point, and fed again.
pub struct StzWordStream {
    state: RefCell<StreamState>,
}

/// stzenginestringwordstreamnew (ring_StringWordStreamNew): an empty stream; case 0 counts case-folded.
pub fn string_word_stream_new(cs: i32) -> Option<StzWordStream> {
    Some(StzWordStream { state: RefCell::new(StreamState { map: FreqMap::new(), order: 0, cs, total: 0 }) })
}

/// stzenginestringwordstreamfeed (ring_StringWordStreamFeed): counts the words of one chunk; nothing for no stream or
/// an empty chunk.
pub fn string_word_stream_feed(st: Option<&StzWordStream>, chunk: &[u8]) {
    let Some(st) = st else { return };
    if chunk.is_empty() {
        return;
    }
    let mut guard = st.state.borrow_mut();
    let StreamState { map, order, cs, total } = &mut *guard;
    let seen = accumulate_words(map, order, chunk, *cs);
    *total += seen;
}

/// stzenginestringwordstreamtop (ring_StringWordStreamTop): the counts so far, ranked as word_freq ranks them; the
/// stream keeps counting. An empty result for no stream.
pub fn string_word_stream_top(st: Option<&StzWordStream>, n_top: i32) -> Option<StzWordFreqResult> {
    let Some(st) = st else { return Some(StzWordFreqResult::new()) };
    Some(snapshot_freq(&st.state.borrow().map, n_top))
}

/// stzenginestringwordstreamtotal (ring_StringWordStreamTotal): every word fed, each time it was fed; 0 for no stream.
pub fn string_word_stream_total(h: Option<&StzWordStream>) -> i64 {
    let Some(st) = h else { return 0 };
    i64::try_from(st.state.borrow().total).expect("more words than the largest i64")
}

/// stzenginestringwordstreamdistinct (ring_StringWordStreamDistinct): how many different keys; 0 for no stream.
pub fn string_word_stream_distinct(h: Option<&StzWordStream>) -> i64 {
    let Some(st) = h else { return 0 };
    i64::try_from(st.state.borrow().map.len()).expect("more keys than the largest i64")
}

/// stzenginestringwordstreamfree (ring_StringWordStreamFree): the stream is freed when the released object is dropped.
pub fn string_word_stream_free(h: Option<StzWordStream>) {
    drop(h);
}

/// stzenginestringcharfreq (ring_StringCharFreq): the CODEPOINTS (each cut by its lead byte's announced length, a byte
/// that leads nothing on its own) and their counts, ranked as word_freq ranks words. Case 0 counts case-folded. An
/// empty result for no string.
pub fn string_char_freq(h: Option<&StzString>, cs: i32, n_top: i32) -> Option<StzWordFreqResult> {
    let Some(s) = h else { return Some(StzWordFreqResult::new()) };
    let src = s.slice();
    let mut map = FreqMap::new();
    let mut order: usize = 0;
    let mut pos: usize = 0;
    while pos < src.len() {
        let cp_len = utf8_seq_len(src[pos]).unwrap_or(1);
        let end = (pos + cp_len).min(src.len());
        let ch = &src[pos..end];
        if cs == 0 {
            if ch.len() == 1 && ch[0] < 0x80 {
                bump(&mut map, &mut order, &[ascii_lower(ch[0])], ch);
            } else if let Some(f) = casefold_alloc(ch) {
                bump(&mut map, &mut order, &f, ch);
            } else {
                bump(&mut map, &mut order, ch, ch);
            }
        } else {
            bump(&mut map, &mut order, ch, ch);
        }
        pos = end;
    }
    Some(finalize_freq(map, n_top))
}

/// The Zig's wordEql: equal bytes with case; without, a case-folded comparison (both folded when their lengths differ,
/// and unequal when either cannot be folded).
fn word_eql(token: &[u8], w: &[u8], cs: i32) -> bool {
    if cs != 0 {
        return token == w;
    }
    if token.len() == w.len() {
        return ci_match(token, w);
    }
    let Some(ft) = casefold_alloc(token) else { return false };
    let Some(fw) = casefold_alloc(w) else { return false };
    ft == fw
}

/// stzenginestringcountwordcs (ring_StringCountWordCS): how many UAX#29 words equal `w`; 0 for no string or an empty
/// word.
pub fn string_count_word_cs(h: Option<&StzString>, w: &[u8], cs: i32) -> i32 {
    let Some(s) = h else { return 0 };
    if w.is_empty() {
        return 0;
    }
    let src = s.slice();
    let mut count: i32 = 0;
    for sp in WordIter::new(&src) {
        if word_eql(&src[sp.start..sp.end], w, cs) {
            count += 1;
        }
    }
    count
}

/// stzenginestringwordngramfreq (ring_StringWordNgramFreq): the runs of `ng` consecutive UAX#29 words, joined by one
/// space, and their counts, ranked as word_freq ranks words. Case 0 counts case-folded. An empty result for no string,
/// an `ng` below 1, or fewer words than `ng`.
pub fn string_word_ngram_freq(h: Option<&StzString>, ng: i32, cs: i32, n_top: i32) -> Option<StzWordFreqResult> {
    let Some(s) = h else { return Some(StzWordFreqResult::new()) };
    if ng <= 0 {
        return Some(StzWordFreqResult::new());
    }
    let n = size_of(ng);
    let src = s.slice();
    let words = words_of(&src);
    if words.len() < n {
        return Some(StzWordFreqResult::new());
    }

    let mut map = FreqMap::new();
    let mut order: usize = 0;
    let mut gram: Vec<u8> = Vec::new();
    let mut foldbuf: Vec<u8> = Vec::new();
    let mut i: usize = 0;
    while i + n <= words.len() {
        gram.clear();
        for j in 0..n {
            if j > 0 {
                gram.push(b' ');
            }
            gram.extend_from_slice(words[i + j]);
        }
        if cs == 0 {
            if is_all_ascii(&gram) {
                foldbuf.clear();
                foldbuf.extend(gram.iter().map(|&c| ascii_lower(c)));
                bump(&mut map, &mut order, &foldbuf, &gram);
            } else if let Some(f) = casefold_alloc(&gram) {
                bump(&mut map, &mut order, &f, &gram);
            } else {
                bump(&mut map, &mut order, &gram, &gram);
            }
        } else {
            bump(&mut map, &mut order, &gram, &gram);
        }
        i += 1;
    }
    Some(finalize_freq(map, n_top))
}

// ---- similarity, collocations, TF-IDF ----------------------------------------------------------------------------------

/// The Zig's foldWholeAlloc: for case 0, the text in ASCII lower case when it is all ASCII, else utf8proc's fold (None
/// when utf8proc refuses it or it is empty); None for any other case.
fn fold_whole(raw: &[u8], cs: i32, is_ascii: bool) -> Option<Vec<u8>> {
    if cs != 0 {
        return None;
    }
    if is_ascii {
        return Some(raw.iter().map(|&c| ascii_lower(c)).collect());
    }
    casefold_alloc(raw)
}

/// The UAX#29 words of `work` in first-appearance order, and how many times each occurs.
fn token_counts(work: &[u8]) -> (Vec<&[u8]>, HashMap<&[u8], f64>) {
    let mut keys: Vec<&[u8]> = Vec::new();
    let mut counts: HashMap<&[u8], f64> = HashMap::new();
    for sp in WordIter::new(work) {
        let t = &work[sp.start..sp.end];
        let v = counts.entry(t).or_insert_with(|| {
            keys.push(t);
            0.0
        });
        *v += 1.0;
    }
    (keys, counts)
}

/// stzenginestringcosinesimilarity (ring_StringCosineSimilarity): the cosine of the two texts' word-count vectors
/// (UAX#29 words; case 0 folds both texts first): 1 for the same words in the same proportions, 0 for no word in
/// common, no string, or a text without words.
pub fn string_cosine_similarity(h: Option<&StzString>, other: &[u8], cs: i32) -> f64 {
    let Some(s) = h else { return 0.0 };
    let a_ascii = s.is_ascii();
    let a_raw = s.slice();
    let fa = fold_whole(&a_raw, cs, a_ascii);
    let fb = fold_whole(other, cs, is_all_ascii(other));
    let wa: &[u8] = fa.as_deref().unwrap_or(&a_raw);
    let wdb: &[u8] = fb.as_deref().unwrap_or(other);

    let (ka, ta) = token_counts(wa);
    let (kb, tb) = token_counts(wdb);
    let mut dot: f64 = 0.0;
    let mut na: f64 = 0.0;
    for k in &ka {
        let v = ta[k];
        na += v * v;
        if let Some(&bv) = tb.get(k) {
            dot += v * bv;
        }
    }
    let mut nb: f64 = 0.0;
    for k in &kb {
        let v = tb[k];
        nb += v * v;
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

/// Higher score first; equal scores keep their place (first appearance). The Zig's comparator is `a > b`.
fn by_score_desc(a: f64, b: f64) -> Ordering {
    b.partial_cmp(&a).unwrap_or(Ordering::Equal)
}

/// stzenginestringcollocations (ring_StringCollocations): the pairs of neighbouring UAX#29 words ("w1 w2", from the
/// folded text for case 0) seen at least `min_count` times, ranked by PMI = ln(count(w1 w2) * words / (count(w1) *
/// count(w2))), highest first, equal PMIs in first-appearance order; all of them for a top of 0 or less, else the top.
/// An empty list for no string or fewer than two words.
pub fn string_collocations(h: Option<&StzString>, min_count: i32, top: i32, cs: i32) -> Option<StzStrListResult> {
    let mut r = StzStrListResult::new();
    let Some(s) = h else { return Some(r) };
    let is_ascii = s.is_ascii();
    let raw = s.slice();
    let folded = fold_whole(&raw, cs, is_ascii);
    let work: &[u8] = folded.as_deref().unwrap_or(&raw);

    let words = words_of(work);
    if words.len() < 2 {
        return Some(r);
    }

    let mut uni: HashMap<&[u8], f64> = HashMap::new();
    for &w in &words {
        *uni.entry(w).or_insert(0.0) += 1.0;
    }
    // bigram counts, keyed by "w1 w2", and the keys in first-appearance order
    let mut big: HashMap<Vec<u8>, i64> = HashMap::new();
    let mut big_order: Vec<Vec<u8>> = Vec::new();
    let mut key: Vec<u8> = Vec::new();
    let mut i: usize = 0;
    while i + 1 < words.len() {
        key.clear();
        key.extend_from_slice(words[i]);
        key.push(b' ');
        key.extend_from_slice(words[i + 1]);
        i += 1;
        if let Some(c) = big.get_mut(key.as_slice()) {
            *c += 1;
            continue;
        }
        big.insert(key.clone(), 1);
        big_order.push(key.clone());
    }

    // @floatFromInt of the word count
    let nu = words.len() as f64;
    let minc = i64::from(min_count);
    let mut entries: Vec<(&[u8], f64)> = Vec::new();
    for phrase in &big_order {
        let cnt = big[phrase.as_slice()];
        if cnt < minc {
            continue;
        }
        let Some(sp) = phrase.iter().position(|&b| b == b' ') else { continue };
        let Some(&c1) = uni.get(&phrase[..sp]) else { continue };
        let Some(&c2) = uni.get(&phrase[sp + 1..]) else { continue };
        // @floatFromInt of the bigram's count
        let cbg = cnt as f64;
        let pmi = (cbg * nu / (c1 * c2)).zln();
        entries.push((phrase.as_slice(), pmi));
    }
    entries.sort_by(|a, b| by_score_desc(a.1, b.1));
    let keep = keep_of(top, entries.len());
    for e in entries.iter().take(keep) {
        r.push(e.0);
    }
    Some(r)
}

/// stzenginestringtfidfkeywords (ring_StringTfidfKeywords): the documents of a NUL-packed text (case 0 folds the whole
/// text first), each one's UAX#29 terms ranked by tf * ln(documents / documents holding the term), highest first, equal
/// scores in first-appearance order, cut to the top (all for 0 or less); a document's keywords joined by NUL, the
/// documents by the byte 1. An empty string for no string or an empty text.
pub fn string_tfidf_keywords(h: Option<&StzString>, n_top: i32, cs: i32) -> Option<StzString> {
    let Some(s) = h else { return str_new() };
    let raw = s.slice();
    if raw.is_empty() {
        return str_new();
    }
    let folded = if cs == 0 { casefold_alloc(&raw) } else { None };
    // NUL folds to NUL, so the documents' bounds hold
    let work: &[u8] = folded.as_deref().unwrap_or(&raw);

    let docs = split_nul(work);
    let nd = docs.len();
    if nd == 0 {
        return str_new();
    }

    // document frequency: how many documents hold each term
    let mut df: HashMap<&[u8], f64> = HashMap::new();
    for &doc in &docs {
        let mut seen: HashSet<&[u8]> = HashSet::new();
        for sp in WordIter::new(doc) {
            let term = &doc[sp.start..sp.end];
            if seen.insert(term) {
                *df.entry(term).or_insert(0.0) += 1.0;
            }
        }
    }

    // @floatFromInt of the document count
    let ndf = nd as f64;
    let keep_n = if n_top <= 0 { usize::MAX } else { size_of(n_top) };
    let mut out: Vec<u8> = Vec::new();
    for (di, &doc) in docs.iter().enumerate() {
        let (terms, tf) = token_counts(doc);
        let mut entries: Vec<(&[u8], f64)> = terms
            .iter()
            .map(|&t| {
                let dfv = df.get(t).copied().unwrap_or(1.0);
                let idf = (ndf / dfv).zln();
                (t, tf[t] * idf)
            })
            .collect();
        entries.sort_by(|a, b| by_score_desc(a.1, b.1));
        let keep = keep_n.min(entries.len());
        if di > 0 {
            out.push(0x01);
        }
        for (j, e) in entries.iter().take(keep).enumerate() {
            if j > 0 {
                out.push(0);
            }
            out.extend_from_slice(e.0);
        }
    }
    Some(StzString::from_vec(out))
}

// ---- sentence statistics and numeric aggregates ------------------------------------------------------------------------

/// stzenginestringsentencestat (ring_StringSentenceStat): over the UAX#29 sentences, mode 0 the most words in one
/// sentence, mode 1 the fewest words in a sentence that has any (0 when none has); 0 for another mode or no string.
pub fn string_sentence_stat(h: Option<&StzString>, mode: i32) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    let mut maxw: i32 = 0;
    let mut minw: i32 = -1;
    for sp in SentenceIter::new(&src) {
        let cur = c_int_of(word_break::count_words(&src[sp.start..sp.end]));
        if cur > maxw {
            maxw = cur;
        }
        if cur > 0 && (minw < 0 || cur < minw) {
            minw = cur;
        }
    }
    match mode {
        0 => maxw,
        1 => {
            if minw < 0 {
                0
            } else {
                minw
            }
        }
        _ => 0,
    }
}

/// A number token's value, as the Zig's std.fmt.parseFloat reads it (correctly rounded); None when it reads nothing.
fn parse_number(tok: &[u8]) -> Option<f64> {
    std::str::from_utf8(tok).ok()?.parse::<f64>().ok()
}

/// stzenginestringnumbersagg (ring_StringNumbersAgg): over the numbers of the text (an optional - before a digit,
/// digits, one optional . and more digits; a final . dropped), mode 0 the sum, 1 the count, 2 the least, 3 the
/// greatest, 4 the mean; 0 for another mode, no number (modes 2 to 4) or no string.
pub fn string_numbers_agg(h: Option<&StzString>, mode: i32) -> f64 {
    let Some(s) = h else { return 0.0 };
    let src = s.slice();
    let mut count: usize = 0;
    let mut sum: f64 = 0.0;
    let mut vmin: f64 = 0.0;
    let mut vmax: f64 = 0.0;
    let mut pos: usize = 0;
    while pos < src.len() {
        let c = src[pos];
        let digit_next = pos + 1 < src.len() && src[pos + 1].is_ascii_digit();
        let is_start = c.is_ascii_digit() || (c == b'-' && digit_next);
        if !is_start {
            pos += 1;
            continue;
        }
        let start = pos;
        if src[pos] == b'-' {
            pos += 1;
        }
        let mut seen_dot = false;
        while pos < src.len() {
            let d = src[pos];
            if d.is_ascii_digit() {
                pos += 1;
            } else if d == b'.' && !seen_dot {
                seen_dot = true;
                pos += 1;
            } else {
                break;
            }
        }
        let mut tok = &src[start..pos];
        if let [head @ .., b'.'] = tok {
            tok = head;
        }
        let Some(v) = parse_number(tok) else { continue };
        count += 1;
        sum += v;
        if count == 1 {
            vmin = v;
            vmax = v;
        } else {
            if v < vmin {
                vmin = v;
            }
            if v > vmax {
                vmax = v;
            }
        }
    }
    // @floatFromInt of the count, in modes 1 and 4
    let n = count as f64;
    match mode {
        0 => sum,
        1 => n,
        2 => {
            if count == 0 {
                0.0
            } else {
                vmin
            }
        }
        3 => {
            if count == 0 {
                0.0
            } else {
                vmax
            }
        }
        4 => {
            if count == 0 {
                0.0
            } else {
                sum / n
            }
        }
        _ => 0.0,
    }
}

// ---- transforms ---------------------------------------------------------------------------------------------------------

/// stzenginestringpluralize (ring_StringPluralize): an English plural by the last bytes -- s, x, z, ch, sh take "es", a
/// y after a consonant becomes "ies", anything else takes "s"; an empty string stays empty; the null handle 0 for no
/// string. Lower-case endings only.
pub fn string_pluralize(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    if src.is_empty() {
        return Some(StzString::from_vec(out));
    }
    out.extend_from_slice(&src);
    let n = src.len();
    let last = src[n - 1];
    if last == b's' || last == b'x' || last == b'z' {
        out.extend_from_slice(b"es");
    } else if last == b'y' && n > 1 {
        let prev_ch = src[n - 2];
        if !(prev_ch == b'a' || prev_ch == b'e' || prev_ch == b'i' || prev_ch == b'o' || prev_ch == b'u') {
            out.pop();
            out.extend_from_slice(b"ies");
        } else {
            out.push(b's');
        }
    } else if n >= 2 && src[n - 2] == b'c' && last == b'h' {
        out.extend_from_slice(b"es");
    } else if n >= 2 && src[n - 2] == b's' && last == b'h' {
        out.extend_from_slice(b"es");
    } else {
        out.push(b's');
    }
    Some(StzString::from_vec(out))
}

const VOWELS: &[u8] = b"aeiouAEIOU";

/// stzenginestringtopiglatin (ring_StringToPigLatin): each word between spaces moved past its first ASCII vowel plus
/// "ay" ("yay" after a word that starts with a vowel, "ay" after one with none); the spaces kept; the null handle 0 for
/// no string.
pub fn string_to_pig_latin(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let mut ii: usize = 0;
    while ii < src.len() {
        if src[ii] == b' ' {
            out.push(b' ');
            ii += 1;
            continue;
        }
        let word_start = ii;
        while ii < src.len() && src[ii] != b' ' {
            ii += 1;
        }
        let word = &src[word_start..ii];
        if VOWELS.contains(&word[0]) {
            out.extend_from_slice(word);
            out.extend_from_slice(b"yay");
        } else {
            let vowel_pos = word.iter().position(|c| VOWELS.contains(c)).unwrap_or(word.len());
            if vowel_pos == word.len() {
                out.extend_from_slice(word);
                out.extend_from_slice(b"ay");
            } else {
                out.extend_from_slice(&word[vowel_pos..]);
                out.extend_from_slice(&word[..vowel_pos]);
                out.extend_from_slice(b"ay");
            }
        }
    }
    Some(StzString::from_vec(out))
}

const NATO: [&[u8]; 26] = [
    b"Alfa", b"Bravo", b"Charlie", b"Delta", b"Echo", b"Foxtrot", b"Golf", b"Hotel", b"India", b"Juliet", b"Kilo",
    b"Lima", b"Mike", b"November", b"Oscar", b"Papa", b"Quebec", b"Romeo", b"Sierra", b"Tango", b"Uniform", b"Victor",
    b"Whiskey", b"X-ray", b"Yankee", b"Zulu",
];

/// stzenginestringtonato (ring_StringToNato): each ASCII letter as its NATO word and each space as "[space]", joined by
/// a space; any other byte left out; the null handle 0 for no string.
pub fn string_to_nato(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let mut first = true;
    for &c in src.iter() {
        let mut idx: Option<u8> = None;
        if c.is_ascii_lowercase() {
            idx = Some(c - b'a');
        }
        if c.is_ascii_uppercase() {
            idx = Some(c - b'A');
        }
        if let Some(i) = idx {
            if !first {
                out.push(b' ');
            }
            out.extend_from_slice(NATO[usize::from(i)]);
            first = false;
        } else if c == b' ' {
            if !first {
                out.push(b' ');
            }
            out.extend_from_slice(b"[space]");
            first = false;
        }
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringmaskemail (ring_StringMaskEmail): the first byte of the local part, a * for each of its other BYTES,
/// then the text from the first @; the text as it is when it holds no @; the null handle 0 for no string.
pub fn string_mask_email(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::new();
    match src.iter().position(|&c| c == b'@') {
        Some(ap) => {
            if ap > 0 {
                out.push(src[0]);
                for _ in 1..ap {
                    out.push(b'*');
                }
            }
            out.extend_from_slice(&src[ap..]);
        }
        None => out.extend_from_slice(&src),
    }
    Some(StzString::from_vec(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    fn text(r: Option<StzString>) -> String {
        String::from_utf8(r.expect("a string").to_vec()).expect("UTF-8")
    }

    fn freq(r: Option<StzWordFreqResult>) -> String {
        let r = r.expect("a result");
        let items: Vec<String> = r
            .words
            .iter()
            .zip(&r.counts)
            .map(|(w, c)| format!("{}={c}", String::from_utf8_lossy(w)))
            .collect();
        format!("{}:{}", r.words.len(), items.join("|"))
    }

    // ---- the Zig's test blocks, with their expectations ----

    #[test]
    fn ngram_count() {
        assert_eq!(string_ngram_count(Some(&st("hello")), 2), 4);
    }

    #[test]
    fn char_ngrams() {
        assert_eq!(text(string_char_ngrams(Some(&st("abc")), 2)), "ab|bc");
    }

    #[test]
    fn word_ngrams() {
        assert_eq!(text(string_word_ngrams(Some(&st("the quick brown")), 2)), "the quick|quick brown");
    }

    #[test]
    fn extract_numbers() {
        assert_eq!(text(string_extract_numbers(Some(&st("call 123 or 456")))), "123 456");
    }

    #[test]
    fn extract_emails() {
        assert_eq!(text(string_extract_emails(Some(&st("contact me@here.com now")))), "me@here.com");
    }

    #[test]
    fn pluralize_regular() {
        assert_eq!(text(string_pluralize(Some(&st("cat")))), "cats");
    }

    #[test]
    fn pluralize_y_ending() {
        assert_eq!(text(string_pluralize(Some(&st("baby")))), "babies");
    }

    #[test]
    fn pig_latin() {
        assert_eq!(text(string_to_pig_latin(Some(&st("hello world")))), "ellohay orldway");
    }

    #[test]
    fn nato_alphabet() {
        assert_eq!(text(string_to_nato(Some(&st("SOS")))), "Sierra Oscar Sierra");
    }

    #[test]
    fn mask_email() {
        assert_eq!(text(string_mask_email(Some(&st("user@example.com")))), "u***@example.com");
    }

    // ---- the guard's cases worked out by hand from the Zig (string_guard_h, helper 1) ----

    #[test]
    fn ngrams_count_codepoints_and_answer_whole() {
        assert_eq!(text(string_ngram(Some(&st("héllo")), 2, 2)), "él");
        assert!(string_ngram(Some(&st("hello")), 2, 5).is_none());
        assert!(string_ngram(Some(&st("hello")), 1, 6).is_none());
        assert_eq!(string_ngram_count(Some(&st("héllo")), 4), 2);
        assert_eq!(text(string_char_ngrams(Some(&st("aéb")), 2)), "aé|éb");
        assert_eq!(text(string_char_ngrams(Some(&st("abc")), 4)), "");
        let long = "a".repeat(4096) + "bc";
        let want = "a".repeat(4096) + "b|" + &"a".repeat(4095) + "bc";
        assert_eq!(text(string_char_ngrams(Some(&st(&long)), 4097)), want);
        let two = text(string_char_ngrams(Some(&st(&long)), 2));
        assert_eq!(two.len(), 12290);
        assert!(two.ends_with("aa|ab|bc"));
        assert_eq!(text(string_word_ngrams(Some(&st("a  b\tc")), 2)), "a  b|b\tc");
        let many = "a ".repeat(1025);
        assert_eq!(text(string_word_ngrams(Some(&st(&many)), 1025)), many[..2049].to_string());
        assert_eq!(text(string_word_ngrams(Some(&st(&many)), 1)).len(), 2049);
    }

    #[test]
    fn extraction_and_aggregates() {
        assert_eq!(text(string_extract_numbers(Some(&st("v1.2.3 and 4.5. and 007")))), "1.2.3 4.5. 007");
        assert_eq!(
            text(string_extract_emails(Some(&st("a@b.c, x.y+z@d-e.org; bad@nodot @lead.com")))),
            "a@b.c x.y+z@d-e.org"
        );
        assert_eq!(text(string_extract_emails(Some(&st("write to me@here.com.")))), "me@here.com.");
        assert_eq!(text(string_extract_words(Some(&st("Hello, world! It's 3.14 o'clock.")))), "Hello world It's 3.14 o'clock");
        let h = st("a 1.5, b -2.25; c 10 d 3.");
        assert_eq!(string_numbers_agg(Some(&h), 0), 12.25);
        assert_eq!(string_numbers_agg(Some(&h), 1), 4.0);
        assert_eq!(string_numbers_agg(Some(&h), 2), -2.25);
        assert_eq!(string_numbers_agg(Some(&h), 3), 10.0);
        assert_eq!(string_numbers_agg(Some(&h), 4), 3.0625);
        assert_eq!(string_numbers_agg(Some(&st("5-3")), 0), 2.0);
        assert_eq!(string_numbers_agg(Some(&st("1.2.3")), 1), 2.0);
    }

    #[test]
    fn frequencies() {
        assert_eq!(freq(string_word_freq(Some(&st("The cat the CAT a")), 0, 0)), "3:The=2|cat=2|a=1");
        assert_eq!(freq(string_word_freq(Some(&st("The cat the CAT a")), 1, 0)), "5:The=1|cat=1|the=1|CAT=1|a=1");
        assert_eq!(freq(string_word_freq(Some(&st("Straße STRASSE strasse")), 0, 0)), "1:Straße=3");
        let big = "A".repeat(300) + " " + &"a".repeat(300);
        let r = string_word_freq(Some(&st(&big)), 0, 0).unwrap();
        assert_eq!((r.words.len(), r.counts[0]), (1, 2));
        assert_eq!(freq(string_char_freq(Some(&st("ÉéE")), 0, 0)), "2:É=2|E=1");
        assert_eq!(freq(string_char_freq(Some(&st("baab")), 1, 1)), "1:b=2");
        assert_eq!(freq(string_word_ngram_freq(Some(&st("New York new york")), 2, 0, 0)), "2:New York=2|York new=1");
        assert_eq!(string_count_word_cs(Some(&st("The THE the then")), b"the", 0), 3);
        assert_eq!(string_count_word_cs(Some(&st("ﬁx fix")), b"FIX", 0), 2);
    }

    #[test]
    fn the_stream_counts_chunk_by_chunk() {
        let s = string_word_stream_new(0).unwrap();
        string_word_stream_feed(Some(&s), b"The cat");
        string_word_stream_feed(Some(&s), b" the dog");
        string_word_stream_feed(Some(&s), b"");
        assert_eq!(string_word_stream_total(Some(&s)), 4);
        assert_eq!(string_word_stream_distinct(Some(&s)), 3);
        assert_eq!(freq(string_word_stream_top(Some(&s), 0)), "3:The=2|cat=1|dog=1");
        string_word_stream_feed(Some(&s), b"ca");
        string_word_stream_feed(Some(&s), b"t");
        assert_eq!(freq(string_word_stream_top(Some(&s), 2)), "2:The=2|cat=1");
        assert_eq!(string_word_stream_distinct(Some(&s)), 5);
    }

    #[test]
    fn similarity_collocations_keywords() {
        assert_eq!(string_cosine_similarity(Some(&st("a b c d")), b"a b e f", 1), 0.5);
        assert_eq!(string_cosine_similarity(Some(&st("a a")), b"a", 1), 1.0);
        assert_eq!(string_cosine_similarity(Some(&st("ÉTÉ")), "été".as_bytes(), 0), 1.0);
        let c = string_collocations(Some(&st("a b a b c d")), 1, 0, 1).unwrap();
        assert_eq!(c.items.len(), 4);
        assert_eq!(c.items[0], b"c d");
        assert_eq!(c.items[3], b"b a");
        let w = "x".repeat(300);
        let z = "y".repeat(300);
        let long = format!("{w} {z} {w} {z}");
        let c = string_collocations(Some(&st(&long)), 2, 0, 1).unwrap();
        assert_eq!(c.items, vec![format!("{w} {z}").into_bytes()]);
        let k = string_tfidf_keywords(Some(&st("apple banana\0apple cherry\0apple banana banana")), 0, 1).unwrap();
        assert_eq!(k.to_vec(), b"banana\0apple\x01cherry\0apple\x01banana\0apple");
        let k = string_tfidf_keywords(Some(&st("Apple X\0apple y")), 1, 0).unwrap();
        assert_eq!(k.to_vec(), b"x\x01y");
        let k = string_tfidf_keywords(Some(&st("a\0\0b")), 0, 1).unwrap();
        assert_eq!(k.to_vec(), b"a\x01\x01b");
    }

    #[test]
    fn sentences_and_transforms() {
        assert_eq!(string_sentence_stat(Some(&st("Hi! How are you? Fine.")), 0), 3);
        assert_eq!(string_sentence_stat(Some(&st("Mr. Smith went. He left.")), 1), 2);
        assert_eq!(string_sentence_stat(Some(&st("...")), 1), 0);
        assert_eq!(text(string_pluralize(Some(&st("y")))), "ys");
        assert_eq!(text(string_pluralize(Some(&st("church")))), "churches");
        assert_eq!(text(string_to_pig_latin(Some(&st("  a  b")))), "  ayay  bay");
        assert_eq!(text(string_to_pig_latin(Some(&st("string rhythm")))), "ingstray rhythmay");
        assert_eq!(text(string_to_nato(Some(&st(" a")))), "[space] Alfa");
        assert_eq!(text(string_to_nato(Some(&st("x1-y")))), "X-ray Yankee");
        assert_eq!(text(string_mask_email(Some(&st("aé@x")))), "a**@x");
        assert_eq!(text(string_mask_email(Some(&st("ab@x@y")))), "a*@x@y");
    }
}
