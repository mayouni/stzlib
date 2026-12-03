//! Text utilities (part H of STRING-SPLIT-01): the English stopwords, readability (Flesch), key phrases (RAKE) and a
//! language guess. Words and sentences are the UAX #29 ones of word_break.rs.
//!
//! Ported from `engine/src/string/textutil.zig` (stzlib 9f08c4dec), with the bridges ring_StringWithoutStopwords,
//! ring_StringIsStopword, ring_StringReadability and ring_StringDetectLanguage, and the list natives of content words
//! and key phrases (native.rs). The stopword list is the embedded `stopwords_en.txt`, read once for the process.
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * a word is lowercased (ASCII) whatever its length: the Zig lowercases in a fixed buffer (128 bytes for the
//!   stopword tests, 256 for a key phrase's word, 512 for a key phrase's text) and keeps a longer one as written, so
//!   for key phrases two spellings of one word past 256 bytes (or of one phrase past 512) count apart there; no
//!   stopword passes 128 bytes, so the stopword answers cannot differ.

use crate::core::{StzString, utf8_decode, utf8_seq_len};
use crate::word_break::{SentenceIter, WordIter, count_words};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

static STOPWORDS_DATA: &[u8] = include_bytes!("../../../src/string/data/stopwords_en.txt");

/// The stopword set: one word a line, a trailing CR dropped, empty lines skipped.
fn stopwords() -> &'static HashSet<&'static [u8]> {
    static SET: OnceLock<HashSet<&'static [u8]>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut set = HashSet::new();
        for raw in STOPWORDS_DATA.split(|&b| b == b'\n') {
            let w = raw.strip_suffix(b"\r").unwrap_or(raw);
            // trimRight of "\r" removes every trailing CR
            let mut w = w;
            while let Some(x) = w.strip_suffix(b"\r") {
                w = x;
            }
            if !w.is_empty() {
                set.insert(w);
            }
        }
        set
    })
}

/// A word in ASCII lower case.
pub(crate) fn lower_ascii(w: &[u8]) -> Vec<u8> {
    w.to_ascii_lowercase()
}

/// True when the lowercased word is an English stopword.
pub(crate) fn is_stopword_lower(lower_key: &[u8]) -> bool {
    stopwords().contains(lower_key)
}

/// Zig's `{d:.N}` of an f64 (std.fmt.float): the shortest digits that read back the same, rounded half up at the
/// first dropped digit and cut at the N-th decimal -- 2.0625 at 3 places is 2.063, where Rust's `{:.3}` writes 2.062.
pub(crate) fn zig_fixed(x: f64, prec: usize) -> String {
    if x.is_nan() {
        return String::from("nan");
    }
    if x.is_infinite() {
        return String::from(if x < 0.0 { "-inf" } else { "inf" });
    }
    let neg = x.is_sign_negative();
    // the shortest decimal digits and their exponent: value = mant * 10^exp
    let (mut mant, mut exp): (u128, i64) = if x == 0.0 {
        (0, 0)
    } else {
        let e = format!("{:e}", x.abs());
        let (m, ex) = e.split_once('e').unwrap_or((e.as_str(), "0"));
        let digits: String = m.chars().filter(|c| *c != '.').collect();
        let ex: i64 = ex.parse().unwrap_or(0);
        let nd = i64::try_from(digits.len()).unwrap_or(1);
        (digits.parse().unwrap_or(0), ex - (nd - 1))
    };
    let digits_of = |v: u128| -> usize { v.to_string().len() };
    let p = i64::try_from(prec).unwrap_or(0);
    // round (decimal mode)
    let olength = digits_of(mant);
    let ol = i64::try_from(olength).unwrap_or(0);
    let mut round_digit: i64 = 0;
    if exp > 0 {
        round_digit = (ol - 1) + p + exp;
    } else {
        let min_exp_required = -exp;
        if p + ol > min_exp_required {
            round_digit = p + ol - min_exp_required;
        }
    }
    if round_digit < ol {
        let mut k = round_digit + 1;
        while k < ol {
            mant /= 10;
            exp += 1;
            k += 1;
        }
        if mant % 10 >= 5 {
            mant /= 10;
            mant += 1;
            exp += 1;
            // std.fmt.float's isPowerOf10, as it is written (true only for 0)
            let mut n = mant;
            let mut all_zero = true;
            while n != 0 {
                if n % 10 != 0 {
                    all_zero = false;
                    break;
                }
                n /= 10;
            }
            if all_zero {
                mant /= 10;
                exp += 1;
            }
        }
    }
    // print (formatDecimal)
    let digits = mant.to_string();
    let olength = i64::try_from(digits.len()).unwrap_or(0);
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    let dp_offset = exp + olength;
    if dp_offset <= 0 {
        out.push_str("0.");
        let dp_index = out.len();
        for _ in 0..(-dp_offset) {
            out.push('0');
        }
        out.push_str(&digits);
        let dp_written = out.len() - dp_index;
        for _ in dp_written..prec {
            out.push('0');
        }
        out.truncate(dp_index + prec - usize::from(prec == 0));
    } else {
        let dp = usize::try_from(dp_offset).unwrap_or(0);
        if dp >= digits.len() {
            out.push_str(&digits);
            for _ in digits.len()..dp {
                out.push('0');
            }
            if prec != 0 {
                out.push('.');
                for _ in 0..prec {
                    out.push('0');
                }
            }
        } else {
            let start = out.len();
            out.push_str(&digits[..dp]);
            out.push('.');
            let dp_index = start + dp + 1;
            out.push_str(&digits[dp..]);
            let dp_written = digits.len() - dp;
            for _ in dp_written..prec {
                out.push('0');
            }
            out.truncate(dp_index + prec - usize::from(prec == 0));
        }
    }
    out
}

/// The word spans of a text, UAX #29.
fn words(src: &[u8]) -> Vec<(usize, usize)> {
    WordIter::new(src).map(|sp| (sp.start, sp.end)).collect()
}

/// `str_content_words`, which the list native stzenginestringcontentwordslist calls (its items joined by NUL bytes, as the Zig answers them)
pub fn str_content_words(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let src = s.to_vec();
    let mut out: Vec<u8> = Vec::new();
    let mut first = true;
    for (a, b) in words(&src) {
        let w = &src[a..b];
        if is_stopword_lower(&lower_ascii(w)) {
            continue;
        }
        if !first {
            out.push(0);
        }
        out.extend_from_slice(w);
        first = false;
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringwithoutstopwords (ring_StringWithoutStopwords)
pub fn string_without_stopwords(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let src = s.to_vec();
    let mut out: Vec<u8> = Vec::new();
    let mut first = true;
    for (a, b) in words(&src) {
        let w = &src[a..b];
        if is_stopword_lower(&lower_ascii(w)) {
            continue;
        }
        if !first {
            out.push(b' ');
        }
        out.extend_from_slice(w);
        first = false;
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringisstopword (ring_StringIsStopword)
pub fn string_is_stopword(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    i32::from(is_stopword_lower(&lower_ascii(&s.to_vec())))
}

fn is_vowel(c: u8) -> bool {
    matches!(c.to_ascii_lowercase(), b'a' | b'e' | b'i' | b'o' | b'u' | b'y')
}

/// A heuristic syllable count: vowel groups, less a silent final e (not after l), at least 1.
fn syllables(word: &[u8]) -> usize {
    if word.is_empty() {
        return 0;
    }
    let mut n: usize = 0;
    let mut prev_v = false;
    for &c in word {
        let v = is_vowel(c);
        if v && !prev_v {
            n += 1;
        }
        prev_v = v;
    }
    let len = word.len();
    if len >= 2 && (word[len - 1] == b'e' || word[len - 1] == b'E') && !(word[len - 2] == b'l' || word[len - 2] == b'L') && n > 1 {
        n -= 1;
    }
    if n == 0 { 1 } else { n }
}

/// Zig's @floatFromInt of a count.
fn f64_of(n: usize) -> f64 {
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// stzenginestringreadability (ring_StringReadability)
pub fn string_readability(h: Option<&StzString>, mode: i32) -> f64 {
    let Some(s) = h else { return 0.0 };
    let src = s.to_vec();
    let mut nwords: usize = 0;
    let mut syl: usize = 0;
    for (a, b) in words(&src) {
        nwords += 1;
        syl += syllables(&src[a..b]);
    }
    if nwords == 0 {
        return 0.0;
    }
    let mut sentences: usize = 0;
    for sp in SentenceIter::new(&src) {
        if count_words(&src[sp.start..sp.end]) > 0 {
            sentences += 1;
        }
    }
    if sentences == 0 {
        sentences = 1;
    }
    let wps = f64_of(nwords) / f64_of(sentences);
    let spw = f64_of(syl) / f64_of(nwords);
    match mode {
        0 => 206.835 - 1.015 * wps - 84.6 * spw,
        1 => 0.39 * wps + 11.8 * spw - 15.59,
        _ => 0.0,
    }
}

/// Anything but blanks between two words breaks a key phrase.
fn is_sep_punct(src: &[u8], a: usize, b: usize) -> bool {
    src[a..b].iter().any(|&c| !(c == b' ' || c == b'\t' || c == b'\n' || c == b'\r'))
}

/// `str_key_phrases`, which the list native stzenginestringkeyphraseslist calls (its items joined by NUL bytes, as the Zig answers them)
///
/// RAKE (Rose et al. 2010): the candidate phrases are the runs of content words between stopwords and punctuation; a
/// word scores deg(w)/freq(w), deg being the summed word counts of the phrases it is in; a phrase scores the sum of its
/// words. Each answer item is "phrase\x01score", the score with 3 decimals, the best first (ties in phrase order).
pub fn str_key_phrases(h: Option<&StzString>, n: i32) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let src = s.to_vec();
    // pass 1: the candidate phrases, each a contiguous span of the text, and each content word's key and phrase
    let mut keys: Vec<Vec<u8>> = Vec::new();
    let mut word_pid: Vec<usize> = Vec::new();
    let mut spans: Vec<[usize; 2]> = Vec::new();
    let mut cur: Option<usize> = None;
    let mut have_prev = false;
    let mut last_end: usize = 0;
    for (a, b) in words(&src) {
        if have_prev && is_sep_punct(&src, last_end, a) {
            cur = None;
        }
        let key = lower_ascii(&src[a..b]);
        if is_stopword_lower(&key) {
            cur = None;
        } else {
            let pid = match cur {
                Some(pid) => {
                    spans[pid][1] = b;
                    pid
                }
                None => {
                    spans.push([a, b]);
                    spans.len() - 1
                }
            };
            cur = Some(pid);
            keys.push(key);
            word_pid.push(pid);
        }
        have_prev = true;
        last_end = b;
    }
    if spans.is_empty() {
        return Some(StzString::new());
    }
    // each phrase's word count
    let mut plen = vec![0usize; spans.len()];
    for &pid in &word_pid {
        plen[pid] += 1;
    }
    // frequency and degree of each word key
    let mut freq: HashMap<&[u8], f64> = HashMap::new();
    let mut deg: HashMap<&[u8], f64> = HashMap::new();
    for (i, key) in keys.iter().enumerate() {
        let l = f64_of(plen[word_pid[i]]);
        *freq.entry(key.as_slice()).or_insert(0.0) += 1.0;
        *deg.entry(key.as_slice()).or_insert(0.0) += l;
    }
    // a phrase's score: the sum of its words' deg/freq
    let mut pscore = vec![0.0f64; spans.len()];
    for (i, key) in keys.iter().enumerate() {
        let f = freq.get(key.as_slice()).copied().unwrap_or(1.0);
        let d = deg.get(key.as_slice()).copied().unwrap_or(0.0);
        pscore[word_pid[i]] += d / f;
    }
    // the phrases, each lowercased text once, in phrase order
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let mut kps: Vec<(&[u8], f64)> = Vec::new();
    for (pid, sp) in spans.iter().enumerate() {
        let text = &src[sp[0]..sp[1]];
        if seen.insert(lower_ascii(text)) {
            kps.push((text, pscore[pid]));
        }
    }
    // the best first; stable, so tied phrases keep their order
    kps.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let limit = if n <= 0 { kps.len() } else { usize::try_from(n).unwrap_or(0).min(kps.len()) };
    let mut out: Vec<u8> = Vec::new();
    for (i, (text, score)) in kps.iter().take(limit).enumerate() {
        if i > 0 {
            out.push(0);
        }
        out.extend_from_slice(text);
        out.push(1);
        out.extend_from_slice(zig_fixed(*score, 3).as_bytes());
    }
    Some(StzString::from_vec(out))
}

/// Distinctive function words per language, in the Zig's order (ties go to the first).
const LANG_MARKERS: [(&str, &[&str]); 6] = [
    (
        "english",
        &[
            "the", "and", "of", "is", "that", "was", "with", "this", "have", "from", "not", "were", "which", "would", "there",
            "their", "what", "when", "your", "about", "these", "been", "they", "will",
        ],
    ),
    (
        "french",
        &[
            "le", "les", "des", "une", "est", "et", "que", "dans", "pour", "sur", "qui", "pas", "avec", "sont", "cette",
            "vous", "nous", "mais", "leur", "être", "aux", "plus", "ces", "aussi",
        ],
    ),
    (
        "spanish",
        &[
            "el", "los", "las", "una", "por", "para", "pero", "muy", "está", "esto", "con", "como", "más", "son", "sus",
            "porque", "también", "cuando", "hola", "gracias",
        ],
    ),
    (
        "german",
        &[
            "der", "die", "das", "und", "ist", "nicht", "ein", "eine", "mit", "auch", "sich", "für", "den", "dem", "wird",
            "sind", "aber", "auf", "von", "zu", "werden", "haben",
        ],
    ),
    (
        "italian",
        &[
            "il", "gli", "della", "degli", "sono", "perché", "anche", "questo", "quello", "molto", "però", "che", "con",
            "non", "delle", "nella", "sono", "come", "più",
        ],
    ),
    (
        "portuguese",
        &[
            "não", "você", "então", "são", "também", "muito", "isso", "uma", "dos", "das", "obrigado", "com", "mais",
            "porque", "está", "seu", "essa", "pela",
        ],
    ),
];

fn is_arabic_cp(cp: u32) -> bool {
    (0x0600..=0x06FF).contains(&cp)
        || (0x0750..=0x077F).contains(&cp)
        || (0x08A0..=0x08FF).contains(&cp)
        || (0xFB50..=0xFDFF).contains(&cp)
        || (0xFE70..=0xFEFF).contains(&cp)
}

/// How many words of the text are markers of one language (a word of more than 64 bytes is none).
fn marker_hits(src: &[u8], markers: &[&str]) -> usize {
    let mut hits: usize = 0;
    for (a, b) in words(src) {
        let w = &src[a..b];
        if w.is_empty() || w.len() > 64 {
            continue;
        }
        let lw = lower_ascii(w);
        if markers.iter().any(|m| m.as_bytes() == lw.as_slice()) {
            hits += 1;
        }
    }
    hits
}

/// stzenginestringdetectlanguage (ring_StringDetectLanguage)
pub fn string_detect_language(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return Some(StzString::new()) };
    let src = s.to_vec();
    // the script: how many letters are of the Arabic script (every non-ASCII codepoint counts as a letter)
    let mut arabic: usize = 0;
    let mut letters: usize = 0;
    let mut i: usize = 0;
    while i < src.len() {
        let b = src[i];
        if b < 0x80 {
            if b.is_ascii_alphabetic() {
                letters += 1;
            }
            i += 1;
            continue;
        }
        let Some(cl) = utf8_seq_len(b) else {
            i += 1;
            continue;
        };
        if i + cl > src.len() {
            break;
        }
        let Some(cp) = utf8_decode(&src[i..i + cl]) else {
            i += cl;
            continue;
        };
        letters += 1;
        if is_arabic_cp(cp) {
            arabic += 1;
        }
        i += cl;
    }
    let name: &str = if letters == 0 {
        "unknown"
    } else if arabic * 2 > letters {
        "arabic"
    } else {
        let mut best_i: usize = 0;
        let mut best_hits: usize = 0;
        for (idx, (_, markers)) in LANG_MARKERS.iter().enumerate() {
            let hits = marker_hits(&src, markers);
            if hits > best_hits {
                best_hits = hits;
                best_i = idx;
            }
        }
        if best_hits == 0 { "unknown" } else { LANG_MARKERS[best_i].0 }
    };
    Some(StzString::from_vec(name.as_bytes().to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    #[test]
    fn detect_language() {
        let en = string_detect_language(Some(&s("the quick brown fox that was running"))).unwrap();
        assert_eq!(en.to_vec(), b"english".to_vec());
        let fr = string_detect_language(Some(&s("le renard brun qui est dans la maison"))).unwrap();
        assert_eq!(fr.to_vec(), b"french".to_vec());
    }

    #[test]
    fn key_phrases_rake() {
        let txt = "Criteria of compatibility of a system of linear Diophantine equations, strict inequations, and nonstrict inequations are considered.";
        let r = str_key_phrases(Some(&s(txt)), 3).unwrap().to_vec();
        let parts: Vec<&[u8]> = r.split(|&b| b == 0).collect();
        assert!(!parts.is_empty() && parts.len() <= 3);
        for p in parts {
            assert!(p.contains(&1));
        }
    }

    #[test]
    fn content_words_drop_stopwords() {
        let r = str_content_words(Some(&s("the quick brown fox and the lazy dog"))).unwrap();
        assert_eq!(r.to_vec(), b"quick\0brown\0fox\0lazy\0dog".to_vec());
    }

    #[test]
    fn zig_fixed_rounds_half_up_on_the_shortest_digits() {
        assert_eq!(zig_fixed(2.0625, 3), "2.063");
        assert_eq!(zig_fixed(4.0, 3), "4.000");
        assert_eq!(zig_fixed(0.0, 3), "0.000");
        assert_eq!(zig_fixed(0.0005, 3), "0.001");
        assert_eq!(zig_fixed(0.0004, 3), "0.000");
        assert_eq!(zig_fixed(9.9996, 3), "10.000");
        assert_eq!(zig_fixed(1.0 / 3.0, 4), "0.3333");
        assert_eq!(zig_fixed(123.456, 0), "123");
    }
}
