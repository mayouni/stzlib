//! The natlang group: eleven measures of a text (`engine/src/natlang.zig`, with `ascii.zig`'s `lower`) and the n-gram
//! model of a corpus (`engine/src/ngram.zig`), ported from stzlib 9f08c4dec function by function.
//!
//! The measures count BYTES as natlang.zig does: a word ends at an ASCII space, tab, LF or CR; char_count counts the
//! bytes that are none of those four; the letter and digit tests are ASCII.
//!
//! The model, as ngram.zig keeps it: the corpus is cut into documents at each LF; a document into tokens at each
//! space, tab, CR or LF; each token is lowercased with Unicode's full case mapping (the unicode group's
//! to_lower_str, over utf8proc). It counts tokens (unigrams), adjacent pairs inside one document (bigrams), the
//! tokens of each document (TF) and the documents holding each token (DF). A word asked of the model is lowercased the
//! same way.
//!
//! Differences from the Zig column, each in the batch report:
//! * a token of any length is lowercased, starts a pair and is counted (NGRAM-TOKMAX, ruled by the desk): ngram.zig
//!   works through a 512-byte token buffer, so it counts a token past 256 bytes as written (not lowercased), lets a
//!   token past 512 bytes start no pair, and drops a pair past 1,025 bytes;
//! * the model's corpus and the words asked of it must be UTF-8, refused at the seam when they are not: ngram.zig
//!   lowercases a token up to its first bad byte and counts what it read;
//! * the vocabulary comes in the order the words were first met, and words of equal count or weight keep that order
//!   in most_frequent and top_terms; ngram.zig answers them in its hash map's order ("no particular order", as
//!   stzCorpus.haro documents it);
//! * a stale or foreign handle is refused; the bridge reads it as no model (0, or nothing);
//! * an allocation the model cannot make stops the process (Rust's allocator); ngram.zig drops that count silently.

use crate::unicode;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use stz_zmath::ZigMath;

// ---- the measures (natlang.zig) ------------------------------------------------------------------------------------

/// `ascii.lower`: an ASCII capital to its small letter, every other byte as it is.
fn lower(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b | 0x20 } else { b }
}

fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'
}

pub fn word_count(data: &[u8]) -> i32 {
    let mut count: i32 = 0;
    let mut in_word = false;
    for &c in data {
        let ws = is_blank(c);
        if !ws && !in_word {
            count += 1;
            in_word = true;
        } else if ws {
            in_word = false;
        }
    }
    count
}

/// A point, ! or ? followed by the end, a space, an LF or a CR ends a sentence (a tab does not); a text with no end
/// is one sentence, a blank one included.
pub fn sentence_count(data: &[u8]) -> i32 {
    if data.is_empty() {
        return 0;
    }
    let mut count: i32 = 0;
    for i in 0..data.len() {
        if (data[i] == b'.' || data[i] == b'!' || data[i] == b'?')
            && (i + 1 >= data.len() || data[i + 1] == b' ' || data[i + 1] == b'\n' || data[i + 1] == b'\r')
        {
            count += 1;
        }
    }
    if count == 0 {
        count = 1;
    }
    count
}

/// The BYTES that are not a blank.
pub fn char_count(data: &[u8]) -> i32 {
    let mut count: i32 = 0;
    for &c in data {
        if !is_blank(c) {
            count += 1;
        }
    }
    count
}

/// The runs of ASCII vowels (y included) of the whole text, at least 1, less a final e of a text of 2 bytes or more
/// when there are two runs or more.
pub fn syllable_count(data: &[u8]) -> i32 {
    if data.is_empty() {
        return 0;
    }
    let mut count: i32 = 0;
    let mut prev_vowel = false;
    for &b in data {
        let c = lower(b);
        let is_vowel = c == b'a' || c == b'e' || c == b'i' || c == b'o' || c == b'u' || c == b'y';
        if is_vowel && !prev_vowel {
            count += 1;
        }
        prev_vowel = is_vowel;
    }
    if count == 0 {
        count = 1;
    }
    if data.len() >= 2 {
        let w = data[data.len() - 1];
        let last = if w.is_ascii_uppercase() { w + 32 } else { w };
        if last == b'e' && count > 1 {
            count -= 1;
        }
    }
    count
}

/// char_count over word_count; 0 for a text with no word.
pub fn avg_word_len(data: &[u8]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let wc = word_count(data);
    if wc == 0 {
        return 0.0;
    }
    f64::from(char_count(data)) / f64::from(wc)
}

/// 1 when no byte is an ASCII small letter (a text with no letter included); 0 for an empty text.
pub fn is_upper(data: &[u8]) -> i32 {
    i32::from(!data.is_empty() && !data.iter().any(u8::is_ascii_lowercase))
}

/// 1 when no byte is an ASCII capital; 0 for an empty text.
pub fn is_lower(data: &[u8]) -> i32 {
    i32::from(!data.is_empty() && !data.iter().any(u8::is_ascii_uppercase))
}

/// 1 when the first byte is an ASCII capital and no other is.
pub fn is_title(data: &[u8]) -> i32 {
    i32::from(!data.is_empty() && data[0].is_ascii_uppercase() && !data[1..].iter().any(u8::is_ascii_uppercase))
}

pub fn has_digits(data: &[u8]) -> i32 {
    i32::from(data.iter().any(u8::is_ascii_digit))
}

/// 1 when every byte is an ASCII letter; 0 for an empty text.
pub fn is_alpha(data: &[u8]) -> i32 {
    i32::from(!data.is_empty() && data.iter().all(u8::is_ascii_alphabetic))
}

/// 1 when every byte is an ASCII letter or digit; 0 for an empty text.
pub fn is_alnum(data: &[u8]) -> i32 {
    i32::from(!data.is_empty() && data.iter().all(u8::is_ascii_alphanumeric))
}

// ---- the n-gram model (ngram.zig) -----------------------------------------------------------------------------------

/// A count per key, and the keys in the order they were first counted.
#[derive(Default)]
struct Counts {
    map: HashMap<Vec<u8>, u32>,
    order: Vec<Vec<u8>>,
}

impl Counts {
    fn bump(&mut self, key: &[u8]) {
        if let Some(c) = self.map.get_mut(key) {
            *c += 1;
        } else {
            self.map.insert(key.to_vec(), 1);
            self.order.push(key.to_vec());
        }
    }

    fn get(&self, key: &[u8]) -> u32 {
        self.map.get(key).copied().unwrap_or(0)
    }

    fn len(&self) -> usize {
        self.order.len()
    }
}

#[derive(Default)]
struct Model {
    uni: Counts,
    bi: Counts,
    docs: Vec<Counts>,
    df: Counts,
    tokens: usize,
}

/// The model a handle names; one call at a time reads or grows it.
pub struct NgramModel(Mutex<Model>);

impl NgramModel {
    fn lock(&self) -> MutexGuard<'_, Model> {
        // a panic while the model was held (an overflowing count) leaves it as far as it got: taken back
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// ngram.zig's lowerTok: the token with Unicode's full lowercase mapping, whole at any length (ngram.zig lowers into a
/// 512-byte buffer and leaves a token past 256 bytes as written: NGRAM-TOKMAX).
fn lower_tok(tok: &[u8]) -> Vec<u8> {
    if tok.is_empty() {
        return tok.to_vec();
    }
    // a token of a UTF-8 text cut at ASCII bytes is UTF-8 (the seam takes the corpus and the words as UTF-8 texts)
    match std::str::from_utf8(tok) {
        Ok(s) => {
            let lowered = unicode::to_lower_str(s);
            if lowered.is_empty() { tok.to_vec() } else { lowered }
        }
        Err(_) => tok.to_vec(),
    }
}

fn is_token_byte(c: u8) -> bool {
    !(c == b'\n' || c == b' ' || c == b'\t' || c == b'\r')
}

/// The lowered tokens of a text, in order.
fn tokens(text: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let n = text.len();
    let mut i = 0;
    while i < n {
        while i < n && !is_token_byte(text[i]) {
            i += 1;
        }
        if i >= n {
            break;
        }
        let start = i;
        while i < n && is_token_byte(text[i]) {
            i += 1;
        }
        out.push(lower_tok(&text[start..i]));
    }
    out
}

/// The key of a pair: the two words and a space between, whole at any length (ngram.zig builds it in a 1,025-byte
/// buffer and drops a longer pair: NGRAM-TOKMAX).
fn pair_key(w1: &[u8], w2: &[u8]) -> Vec<u8> {
    let mut k = Vec::with_capacity(w1.len() + 1 + w2.len());
    k.extend_from_slice(w1);
    k.push(b' ');
    k.extend_from_slice(w2);
    k
}

/// ngram.zig's processDoc: one document's tokens into the unigrams, the bigrams, a new TF map and the DF. Every token
/// starts a pair with the next (ngram.zig keeps the previous token in a 512-byte buffer and lets a longer one start
/// none: NGRAM-TOKMAX).
fn process_doc(m: &mut Model, seg: &[u8]) {
    let mut doc = Counts::default();
    let mut prev: Option<Vec<u8>> = None;
    for cur in tokens(seg) {
        m.uni.bump(&cur);
        doc.bump(&cur);
        m.tokens += 1;
        if let Some(p) = prev.as_deref() {
            m.bi.bump(&pair_key(p, &cur));
        }
        prev = Some(cur);
    }
    for k in &doc.order {
        m.df.bump(k);
    }
    m.docs.push(doc);
}

/// The model of a corpus whose documents are joined by LF; the text after the last LF is a document too, an empty one
/// included.
pub fn train(text: &str) -> NgramModel {
    let mut m = Model::default();
    for seg in text.as_bytes().split(|&c| c == b'\n') {
        process_doc(&mut m, seg);
    }
    NgramModel(Mutex::new(m))
}

/// One more document, whole (an LF inside it is one more blank): the model training on all of them would make.
pub fn add_doc(m: Option<&NgramModel>, text: &str) {
    if let Some(m) = m {
        process_doc(&mut m.lock(), text.as_bytes());
    }
}

/// The model's memory, freed; a stale handle releases nothing.
pub fn free(m: Option<NgramModel>) {
    drop(m);
}

pub fn vocab_size(m: Option<&NgramModel>) -> usize {
    m.map_or(0, |m| m.lock().uni.len())
}

pub fn token_count(m: Option<&NgramModel>) -> usize {
    m.map_or(0, |m| m.lock().tokens)
}

pub fn doc_count(m: Option<&NgramModel>) -> usize {
    m.map_or(0, |m| m.lock().docs.len())
}

pub fn uni_count(m: Option<&NgramModel>, w: &str) -> u32 {
    m.map_or(0, |m| m.lock().uni.get(&lower_tok(w.as_bytes())))
}

/// The count of `w` in document `doc_idx`, counted from 1; 0 outside the documents.
pub fn tf(m: Option<&NgramModel>, w: &str, doc_idx: usize) -> u32 {
    let Some(m) = m else {
        return 0;
    };
    let g = m.lock();
    match doc_idx.checked_sub(1).and_then(|i| g.docs.get(i)) {
        Some(doc) => doc.get(&lower_tok(w.as_bytes())),
        None => 0,
    }
}

pub fn df(m: Option<&NgramModel>, w: &str) -> u32 {
    m.map_or(0, |m| m.lock().df.get(&lower_tok(w.as_bytes())))
}

/// ngram.zig's idf: ln((1 + D) / (1 + df(w))) + 1, D the number of documents.
fn idf_of(g: &Model, w: &[u8]) -> f64 {
    // @floatFromInt of two counts: the nearest doubles, as `as` gives them
    let d = g.docs.len() as f64;
    let dfw = f64::from(g.df.get(&lower_tok(w)));
    ((1.0 + d) / (1.0 + dfw)).zln() + 1.0
}

pub fn idf(m: Option<&NgramModel>, w: &str) -> f64 {
    m.map_or(0.0, |m| idf_of(&m.lock(), w.as_bytes()))
}

fn bi_count(g: &Model, w1: &[u8], w2: &[u8]) -> u32 {
    g.bi.get(&pair_key(w1, w2))
}

/// The Laplace-smoothed chance that w2 follows w1: (count of the pair + 1) / (count of w1 + vocabulary size).
pub fn bigram_prob(m: Option<&NgramModel>, w1: &str, w2: &str) -> f64 {
    let Some(m) = m else {
        return 0.0;
    };
    let g = m.lock();
    let lw1 = lower_tok(w1.as_bytes());
    let lw2 = lower_tok(w2.as_bytes());
    let bi = f64::from(bi_count(&g, &lw1, &lw2));
    let uni = f64::from(g.uni.get(&lw1));
    // a vocabulary's size as @floatFromInt gives it
    let v = g.uni.len() as f64;
    (bi + 1.0) / (uni + v)
}

/// The sum of the natural logarithms of the smoothed chances of the query's adjacent pairs.
pub fn log_prob(m: Option<&NgramModel>, query: &str) -> f64 {
    let Some(m) = m else {
        return 0.0;
    };
    let g = m.lock();
    // as above
    let v = g.uni.len() as f64;
    let mut total = 0.0;
    let mut prev: Option<Vec<u8>> = None;
    for cur in tokens(query.as_bytes()) {
        if let Some(p) = prev.as_deref() {
            let bi = f64::from(bi_count(&g, p, &cur));
            let uni = f64::from(g.uni.get(p));
            total += ((bi + 1.0) / (uni + v)).zln();
        }
        prev = Some(cur);
    }
    total
}

/// The `n` commonest words with their counts, the highest first (a stable sort, over the order of first meeting);
/// None for no model.
pub fn most_frequent(m: Option<&NgramModel>, n: usize) -> Option<Vec<(Vec<u8>, u32)>> {
    let g = m?.lock();
    let mut entries: Vec<(Vec<u8>, u32)> = g.uni.order.iter().map(|w| (w.clone(), g.uni.get(w))).collect();
    entries.sort_by(|a, b| b.1.cmp(&a.1));
    entries.truncate(n);
    Some(entries)
}

/// The `n` words of document `doc_idx` (from 1) with the highest TF-IDF, the highest first; an empty list for a
/// document that does not exist; None for no model.
pub fn top_terms(m: Option<&NgramModel>, doc_idx: usize, n: usize) -> Option<Vec<(Vec<u8>, f64)>> {
    let g = m?.lock();
    let Some(doc) = doc_idx.checked_sub(1).and_then(|i| g.docs.get(i)) else {
        return Some(Vec::new());
    };
    let mut entries: Vec<(Vec<u8>, f64)> =
        doc.order.iter().map(|w| (w.clone(), f64::from(doc.get(w)) * idf_of(&g, w))).collect();
    entries.sort_by(|a, b| b.1.total_cmp(&a.1));
    entries.truncate(n);
    Some(entries)
}

/// Every distinct word, in the order first met; None for no model.
pub fn vocab(m: Option<&NgramModel>) -> Option<Vec<Vec<u8>>> {
    Some(m?.lock().uni.order.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zig_files_tests() {
        assert_eq!(word_count(b"hello world foo bar"), 4);
        assert_eq!(word_count(b"  a  b  c  "), 3);
        assert_eq!(sentence_count(b"Hello. World."), 2);
        assert_eq!(sentence_count(b"Hello"), 1);
        assert_eq!(char_count(b"hello world"), 10);
        assert_eq!(syllable_count(b"hello"), 2);
        assert_eq!(syllable_count(b"beautiful"), 3);
        assert!((3.0..4.0).contains(&avg_word_len(b"hi there")));
        assert_eq!(is_title(b"hELLO"), 0);
        assert_eq!(is_alnum(b"Hello1"), 1);
        let m = train("the cat\nthe dog");
        assert_eq!(doc_count(Some(&m)), 2);
        assert_eq!(uni_count(Some(&m), "THE"), 2);
        assert_eq!(idf(Some(&m), "the"), 1.0);
    }
}
