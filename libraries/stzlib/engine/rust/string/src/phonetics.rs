//! Phonetic keys (part H of STRING-SPLIT-01): Soundex and Metaphone collapse a word to a key, so that similar-sounding
//! words compare equal ("Robert" and "Rupert" are R163). English-oriented, byte by byte, ASCII letters only.
//!
//! Ported from `engine/src/string/phonetics.zig` (stzlib 9f08c4dec), with the bridges ring_StringSoundex and
//! ring_StringMetaphone, which hand the handle through: the null handle 0 answers no string.
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * Metaphone reads the whole word: the Zig copies at most 256 bytes into a fixed buffer, so a word whose key is still
//!   short after its 256th byte loses the rest of its key there.

use crate::core::{StzString, is_vowel_ascii};

fn upper(c: u8) -> u8 {
    c.to_ascii_uppercase()
}

/// The Soundex digit of a letter ('0' for a vowel, h, w, y, and anything that is no ASCII letter).
fn soundex_code(c: u8) -> u8 {
    const MAP: [u8; 26] = *b"01230120022455012623010202";
    if c.is_ascii_lowercase() {
        return MAP[usize::from(c - b'a')];
    }
    if c.is_ascii_uppercase() {
        return MAP[usize::from(c - b'A')];
    }
    b'0'
}

/// stzenginestringsoundex (ring_StringSoundex)
pub fn string_soundex(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.to_vec();
    let mut out: Vec<u8> = Vec::new();
    let Some(&c0) = src.first() else {
        return Some(StzString::from_vec(out));
    };
    // the first letter, upper case
    let first = upper(c0);
    out.push(first);
    let mut count: usize = 1;
    let mut last_code = soundex_code(first);
    let mut idx: usize = 1;
    while idx < src.len() && count < 4 {
        let code = soundex_code(src[idx]);
        if code != b'0' && code != last_code {
            out.push(code);
            count += 1;
        }
        if code != b'0' {
            last_code = code;
        }
        idx += 1;
    }
    while count < 4 {
        out.push(b'0');
        count += 1;
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringmetaphone (ring_StringMetaphone)
pub fn string_metaphone(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let word: Vec<u8> = s.to_vec().iter().map(|&c| upper(c)).collect();
    let wlen = word.len();
    let mut out: Vec<u8> = Vec::new();
    if wlen == 0 {
        return Some(StzString::from_vec(out));
    }
    // drop an initial silent consonant pair
    let mut start: usize = 0;
    if wlen >= 2 {
        let pair = [word[0], word[1]];
        if [b"AE", b"GN", b"KN", b"PN", b"WR"].iter().any(|p| **p == pair) {
            start = 1;
        }
    }
    let at = |k: usize| if k < wlen { word[k] } else { 0 };
    let mut code_len: usize = 0;
    let mut prev: u8 = 0;
    let mut i: usize = start;
    while i < wlen && code_len < 6 {
        let c = word[i];
        let next = at(i + 1);
        if c == prev && c != b'C' {
            i += 1;
            continue;
        }
        let mut emit: u8 = 0;
        let mut skip: usize = 1;
        match c {
            b'B' => {
                if i == 0 || word[i - 1] != b'M' {
                    emit = b'B';
                }
            }
            b'C' => {
                if next == b'H' {
                    emit = b'X';
                    skip = 2;
                } else if next == b'I' || next == b'E' || next == b'Y' {
                    emit = b'S';
                } else {
                    emit = b'K';
                }
            }
            b'D' => {
                let soft = i + 2 < wlen && matches!(word[i + 2], b'I' | b'E' | b'Y');
                emit = if next == b'G' && soft { b'J' } else { b'T' };
            }
            b'F' => emit = b'F',
            b'G' => {
                if next == b'H' && i + 2 < wlen && !is_vowel_ascii(word[i + 2]) {
                    i += 2;
                    continue;
                } else if i > 0 && (next == b'N' || next == 0) {
                    // a silent G at the end
                } else if next == b'N' && i + 2 < wlen && word[i + 2] == b'E' && i + 3 >= wlen {
                    // a silent GNE
                } else {
                    emit = if next == b'I' || next == b'E' || next == b'Y' { b'J' } else { b'K' };
                }
            }
            b'H' => {
                if is_vowel_ascii(next) && (i == 0 || !is_vowel_ascii(word[i - 1])) {
                    emit = b'H';
                }
            }
            b'J' => emit = b'J',
            b'K' => {
                if i == 0 || word[i - 1] != b'C' {
                    emit = b'K';
                }
            }
            b'L' => emit = b'L',
            b'M' => emit = b'M',
            b'N' => emit = b'N',
            b'P' => {
                if next == b'H' {
                    emit = b'F';
                    skip = 2;
                } else {
                    emit = b'P';
                }
            }
            b'Q' => emit = b'K',
            b'R' => emit = b'R',
            b'S' => {
                if next == b'H' {
                    emit = b'X';
                    skip = 2;
                } else if next == b'I' && i + 2 < wlen && (word[i + 2] == b'O' || word[i + 2] == b'A') {
                    emit = b'X';
                    skip = 3;
                } else {
                    emit = b'S';
                }
            }
            b'T' => {
                if next == b'H' {
                    emit = b'0'; // theta
                    skip = 2;
                } else if next == b'I' && i + 2 < wlen && (word[i + 2] == b'O' || word[i + 2] == b'A') {
                    emit = b'X';
                } else {
                    emit = b'T';
                }
            }
            b'V' => emit = b'F',
            b'W' | b'Y' => {
                if is_vowel_ascii(next) {
                    emit = c;
                }
            }
            b'X' => {
                out.extend_from_slice(b"KS");
                code_len += 2;
                prev = b'S';
                i += 1;
                continue;
            }
            b'Z' => emit = b'S',
            _ => {}
        }
        if emit != 0 {
            out.push(emit);
            code_len += 1;
        }
        prev = c;
        i += skip;
    }
    Some(StzString::from_vec(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(f: fn(Option<&StzString>) -> Option<StzString>, w: &str) -> Vec<u8> {
        let s = StzString::from_vec(w.as_bytes().to_vec());
        f(Some(&s)).unwrap().to_vec()
    }

    #[test]
    fn soundex() {
        assert_eq!(key(string_soundex, "Robert"), b"R163".to_vec());
        assert_eq!(key(string_soundex, "Rupert"), b"R163".to_vec());
        assert_eq!(key(string_soundex, ""), b"".to_vec());
        assert!(string_soundex(None).is_none());
    }

    #[test]
    fn metaphone() {
        assert_eq!(key(string_metaphone, "Smith"), b"SM0".to_vec());
        assert_eq!(key(string_metaphone, "Knight"), b"NT".to_vec());
    }
}
