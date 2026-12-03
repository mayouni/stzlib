//! The text group: paragraphs, sentences, words, characters, lines, syllables, two readability scores and a cut by
//! words -- ported from `engine/src/text.zig` at stzlib 9f08c4dec, function by function, with `ascii.zig`'s `lower`,
//! the one name of that file text.zig uses.
//!
//! Every count is of BYTES, as text.zig counts them: a word ends at an ASCII space, tab, CR or LF; `char_count` counts
//! the bytes that are none of those four; a syllable is a run of the ASCII vowels a e i o u y inside a run of ASCII
//! letters and the apostrophe, so a byte past 127 ends a word.
//!
//! Two differences from the Zig column, each in the group's report:
//! * `split_paragraphs`, `split_sentences` and `truncate` answer their whole text; the Zig bridge writes them into a
//!   65,536-byte buffer and cuts what does not fit (text.zig's `max` is that buffer's size, so it is not a parameter
//!   here);
//! * the two readability scores refuse a text whose score times 100 passes a 32-bit integer, the type text.zig keeps
//!   it in; Zig's `@intFromFloat` stops the host there.

use stz_seam::exact_i64;

/// `ascii.lower`: an ASCII capital to its small letter, every other byte as it is.
fn lower(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b | 0x20 } else { b }
}

/// The four blanks of text.zig: space, tab, CR, LF.
fn is_blank(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n' || b == b'\r'
}

/// `std.mem.trim(u8, s, " \t\r\n")`.
fn trim(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut z = s.len();
    while a < z && is_blank(s[a]) {
        a += 1;
    }
    while z > a && is_blank(s[z - 1]) {
        z -= 1;
    }
    &s[a..z]
}

/// text.zig's BufWriter, without its bound: a part after the first is preceded by one LF.
fn put(out: &mut Vec<u8>, part: &[u8]) {
    if !out.is_empty() {
        out.push(b'\n');
    }
    out.extend_from_slice(part);
}

// ---- paragraphs --------------------------------------------------------------------------------------------------------

pub fn split_paragraphs(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if data.is_empty() {
        return out;
    }
    let mut start = 0;
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'\n' {
            let mut nl_count = 1;
            let mut j = i + 1;
            while j < data.len() && is_blank(data[j]) {
                if data[j] == b'\n' {
                    nl_count += 1;
                }
                j += 1;
            }
            if nl_count >= 2 {
                let para = trim(&data[start..i]);
                if !para.is_empty() {
                    put(&mut out, para);
                }
                start = j;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let last = trim(&data[start..]);
    if !last.is_empty() {
        put(&mut out, last);
    }
    out
}

pub fn paragraph_count(data: &[u8]) -> i32 {
    if data.is_empty() {
        return 0;
    }
    let mut count: i32 = 0;
    let mut in_text = false;
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'\n' {
            let mut nl_count = 1;
            let mut j = i + 1;
            while j < data.len() && is_blank(data[j]) {
                if data[j] == b'\n' {
                    nl_count += 1;
                }
                j += 1;
            }
            if nl_count >= 2 && in_text {
                count += 1;
                in_text = false;
            }
            i = j;
        } else if data[i] != b' ' && data[i] != b'\t' && data[i] != b'\r' {
            in_text = true;
            i += 1;
        } else {
            i += 1;
        }
    }
    if in_text {
        count += 1;
    }
    count
}

// ---- sentences ---------------------------------------------------------------------------------------------------------

fn is_sentence_end(data: &[u8], pos: usize) -> bool {
    if pos >= data.len() {
        return false;
    }
    let ch = data[pos];
    if ch != b'.' && ch != b'!' && ch != b'?' {
        return false;
    }
    if ch == b'.' {
        if pos > 0 && pos + 1 < data.len() {
            let prev = data[pos - 1];
            let next = data[pos + 1];
            // a lone capital before the point is an initial (`pos == 1` cannot hold beside `pos >= 2`: kept as
            // text.zig writes it)
            if prev.is_ascii_uppercase()
                && (next == b' ' || next == b'\n')
                && pos >= 2
                && (data[pos - 2] == b' ' || data[pos - 2] == b'\n' || pos == 1)
            {
                return false;
            }
        }
        if pos + 1 < data.len() && data[pos + 1].is_ascii_digit() {
            return false;
        }
        if pos + 1 < data.len() && data[pos + 1] == b'.' {
            return false;
        }
    }
    if pos + 1 >= data.len() {
        return true;
    }
    let after = data[pos + 1];
    after == b' ' || after == b'\n' || after == b'\r' || after == b'\t'
}

pub fn sentence_count(data: &[u8]) -> i32 {
    if data.is_empty() {
        return 0;
    }
    let mut count: i32 = 0;
    for i in 0..data.len() {
        if is_sentence_end(data, i) {
            count += 1;
        }
    }
    if count == 0 && !trim(data).is_empty() {
        count = 1;
    }
    count
}

pub fn split_sentences(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if data.is_empty() {
        return out;
    }
    let mut start = 0;
    for i in 0..data.len() {
        if is_sentence_end(data, i) {
            // start <= i: start only passes spaces and tabs, and a sentence ends on a point, ! or ?
            let sent = trim(&data[start..=i]);
            if !sent.is_empty() {
                put(&mut out, sent);
            }
            start = i + 1;
            while start < data.len() && (data[start] == b' ' || data[start] == b'\t') {
                start += 1;
            }
        }
    }
    let last = trim(&data[start..]);
    if !last.is_empty() {
        put(&mut out, last);
    }
    out
}

// ---- words, characters, lines ------------------------------------------------------------------------------------------

pub fn word_count(data: &[u8]) -> i32 {
    let mut count: i32 = 0;
    let mut in_word = false;
    for &ch in data {
        if is_blank(ch) {
            if in_word {
                count += 1;
                in_word = false;
            }
        } else {
            in_word = true;
        }
    }
    if in_word {
        count += 1;
    }
    count
}

/// The BYTES that are not a blank: e-acute counts 2.
pub fn char_count(data: &[u8]) -> i32 {
    let mut count: i32 = 0;
    for &ch in data {
        if !is_blank(ch) {
            count += 1;
        }
    }
    count
}

pub fn line_count(data: &[u8]) -> i32 {
    if data.is_empty() {
        return 0;
    }
    let mut count: i32 = 1;
    for &ch in data {
        if ch == b'\n' {
            count += 1;
        }
    }
    count
}

// ---- readability -------------------------------------------------------------------------------------------------------

fn count_syllables(word: &[u8]) -> u32 {
    if word.is_empty() {
        return 0;
    }
    let mut count: u32 = 0;
    let mut prev_vowel = false;
    for &ch in word {
        let l = lower(ch);
        let is_vowel = l == b'a' || l == b'e' || l == b'i' || l == b'o' || l == b'u' || l == b'y';
        if is_vowel && !prev_vowel {
            count += 1;
        }
        prev_vowel = is_vowel;
    }
    if count == 0 {
        count = 1;
    }
    if word.len() > 2 {
        let w = word[word.len() - 1];
        let last = if w.is_ascii_uppercase() { w + 32 } else { w };
        if last == b'e' && count > 1 {
            count -= 1;
        }
    }
    count
}

/// Zig's `@intCast` of a word's syllables to the i32 total: it cannot fail for a text Haro holds (a word of 2^31
/// syllables is 4 GB), and would stop the host where this panics, which the seam refuses.
fn as_total(n: u32) -> i32 {
    i32::try_from(n).expect("a word's syllables pass a 32-bit integer")
}

pub fn syllable_count(data: &[u8]) -> i32 {
    if data.is_empty() {
        return 0;
    }
    let mut total: i32 = 0;
    let mut start = 0;
    let mut in_word = false;
    for (i, &ch) in data.iter().enumerate() {
        let is_alpha = ch.is_ascii_alphabetic() || ch == b'\'';
        if is_alpha {
            if !in_word {
                start = i;
            }
            in_word = true;
        } else if in_word {
            total += as_total(count_syllables(&data[start..i]));
            in_word = false;
        }
    }
    if in_word {
        total += as_total(count_syllables(&data[start..]));
    }
    total
}

/// `@intFromFloat(@round(score * 100))` into text.zig's i32, then the bridge's division by 100. Rust's `round`, like
/// Zig's `@round`, takes a half away from zero.
fn hundredths(score: f64) -> Result<f64, String> {
    let r = (score * 100.0).round();
    match exact_i64(r).and_then(|x| i32::try_from(x).ok()) {
        Some(x) => Ok(f64::from(x) / 100.0),
        None => Err(format!("the score times 100, {r}, passes the 32-bit integer text.zig keeps it in")),
    }
}

pub fn flesch_reading_ease(data: &[u8]) -> Result<f64, String> {
    let words = word_count(data);
    let sents = sentence_count(data);
    let sylls = syllable_count(data);
    if words == 0 || sents == 0 {
        return Ok(0.0);
    }
    let asl = f64::from(words) / f64::from(sents);
    let asw = f64::from(sylls) / f64::from(words);
    let score = 206.835 - 1.015 * asl - 84.6 * asw;
    hundredths(score)
}

pub fn flesch_kincaid_grade(data: &[u8]) -> Result<f64, String> {
    let words = word_count(data);
    let sents = sentence_count(data);
    let sylls = syllable_count(data);
    if words == 0 || sents == 0 {
        return Ok(0.0);
    }
    let asl = f64::from(words) / f64::from(sents);
    let asw = f64::from(sylls) / f64::from(words);
    let grade = 0.39 * asl + 11.8 * asw - 15.59;
    hundredths(grade)
}

// ---- truncate ----------------------------------------------------------------------------------------------------------

/// The text up to the blank after its `max_words`-th word, then "..."; the whole text when it has no such blank.
pub fn truncate(data: &[u8], max_words: i32) -> Vec<u8> {
    if data.is_empty() || max_words <= 0 {
        return Vec::new();
    }
    // max_words > 0, so it is a size
    let mw = usize::try_from(max_words).unwrap_or(usize::MAX);
    let mut word_count: usize = 0;
    let mut cut_pos = data.len();
    let mut in_word = false;
    for (i, &ch) in data.iter().enumerate() {
        if is_blank(ch) {
            if in_word {
                word_count += 1;
                if word_count >= mw {
                    cut_pos = i;
                    break;
                }
                in_word = false;
            }
        } else {
            in_word = true;
        }
    }
    let mut out = data[..cut_pos].to_vec();
    if cut_pos < data.len() {
        out.extend_from_slice(b"...");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_zig_files_tests() {
        assert_eq!(paragraph_count(b"First paragraph.\n\nSecond paragraph.\n\nThird paragraph."), 3);
        assert_eq!(sentence_count(b"Hello world. How are you? I am fine!"), 3);
        assert_eq!(word_count(b"The quick brown fox jumps"), 5);
        assert_eq!(char_count(b"ab cd ef"), 6);
        assert_eq!(line_count(b"line1\nline2\nline3"), 3);
        assert!(syllable_count(b"beautiful") >= 3);
        assert_eq!(truncate(b"The quick brown fox jumps over the lazy dog", 4), b"The quick brown fox...");
        assert_eq!(truncate(b"Hi there", 10), b"Hi there");
    }
}
