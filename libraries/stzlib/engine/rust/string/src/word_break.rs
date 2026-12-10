//! Part A of STRING-SPLIT-01: word and sentence boundaries (a pragmatic UAX #29), ported from
//! `engine/src/string/word_break.zig` at stzlib 9f08c4dec. Used by textutil and textstats (part H).
//!
//! Spans are BYTE offsets, `start` included and `end` excluded. A byte that starts no valid UTF-8 sequence is read
//! as a codepoint of its own value, one byte long, as Zig's `decodeAt` reads it.

use crate::{ascii, unicode};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Other,
    Cr,
    Lf,
    Newline,
    Extend,
    Zwj,
    Format,
    /// ALetter, Hebrew_Letter folded in
    Aletter,
    Numeric,
    Katakana,
    /// connector punctuation (the underscore)
    Extnumlet,
    Midletter,
    Midnum,
    Midnumlet,
    Squote,
    Dquote,
    /// CJK ideographs and Hiragana, a word per codepoint
    Ideo,
    Wsegspace,
}

fn ascii_class(b: u8) -> Class {
    if b.is_ascii_alphabetic() {
        return Class::Aletter;
    }
    if b.is_ascii_digit() {
        return Class::Numeric;
    }
    match b {
        0x0D => Class::Cr,
        0x0A => Class::Lf,
        0x0B | 0x0C => Class::Newline,
        0x27 => Class::Squote,
        0x22 => Class::Dquote,
        0x2E => Class::Midnumlet,
        0x2C | 0x3B => Class::Midnum,
        0x5F => Class::Extnumlet,
        0x20 => Class::Wsegspace,
        _ => Class::Other,
    }
}

pub fn class_of(cp: u32) -> Class {
    if cp < 0x80 {
        return ascii_class(u8::try_from(cp).expect("below 0x80"));
    }
    match cp {
        0x200D => return Class::Zwj,
        0x0085 | 0x2028 | 0x2029 => return Class::Newline,
        0x00B7 | 0x0387 | 0x05F4 | 0x2027 => return Class::Midletter,
        0x055F | 0x066C | 0xFE50 | 0xFE54 | 0xFF0C | 0xFF1B => return Class::Midnum,
        0x2018 | 0x2019 | 0x2024 | 0xFE52 | 0xFF07 | 0xFF0E => return Class::Midnumlet,
        0x00A0 | 0x200E | 0x200F => return Class::Format,
        _ => {}
    }
    if matches!(cp, 0x30A1..=0x30FA | 0x30FD..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9D) {
        return Class::Katakana;
    }
    if matches!(cp, 0x3040..=0x309F | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F) {
        return Class::Ideo;
    }
    if (0x1F000..=0x1FAFF).contains(&cp) {
        return Class::Other;
    }
    let cat = unicode::category(i32::try_from(cp).expect("a codepoint below 2^21"));
    match cat {
        unicode::CAT_LU | unicode::CAT_LL | unicode::CAT_LT | unicode::CAT_LM | unicode::CAT_LO | unicode::CAT_NL => Class::Aletter,
        unicode::CAT_MN | unicode::CAT_MC | unicode::CAT_ME => Class::Extend,
        unicode::CAT_ND => Class::Numeric,
        unicode::CAT_PC => Class::Extnumlet,
        unicode::CAT_CF => Class::Format,
        unicode::CAT_ZS => Class::Wsegspace,
        _ => Class::Other,
    }
}

fn is_word_start(c: Class) -> bool {
    matches!(c, Class::Aletter | Class::Numeric | Class::Katakana | Class::Ideo)
}

fn is_mid(c: Class) -> bool {
    matches!(c, Class::Midletter | Class::Midnum | Class::Midnumlet | Class::Squote | Class::Dquote)
}

fn is_ignorable(c: Class) -> bool {
    matches!(c, Class::Extend | Class::Format | Class::Zwj)
}

fn joins_direct(prev: Class, cur: Class) -> bool {
    match prev {
        Class::Aletter | Class::Numeric => matches!(cur, Class::Aletter | Class::Numeric | Class::Extnumlet),
        Class::Katakana => matches!(cur, Class::Katakana | Class::Extnumlet),
        Class::Extnumlet => matches!(cur, Class::Aletter | Class::Numeric | Class::Katakana | Class::Extnumlet),
        _ => false,
    }
}

fn mid_joins(prev: Class, mid: Class, after: Class) -> bool {
    if prev == Class::Aletter && after == Class::Aletter {
        return matches!(mid, Class::Midletter | Class::Midnumlet | Class::Squote);
    }
    if prev == Class::Numeric && after == Class::Numeric {
        return matches!(mid, Class::Midnum | Class::Midnumlet | Class::Squote);
    }
    false
}

/// The codepoint at `i` and its length; a byte that starts no valid sequence (or one cut by the end) is itself.
fn decode_at(src: &[u8], i: usize) -> (u32, usize) {
    let b = src[i];
    if b < 0x80 {
        return (u32::from(b), 1);
    }
    let Some(l) = crate::core::utf8_seq_len(b) else { return (u32::from(b), 1) };
    if i + l > src.len() {
        return (u32::from(b), 1);
    }
    match crate::core::utf8_decode(&src[i..i + l]) {
        Some(cp) => (cp, l),
        None => (u32::from(b), 1),
    }
}

/// A span of bytes: `start` included, `end` excluded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

/// The words of a text, in order. With `bigram`, an ideograph followed by another makes a word of the two.
pub struct WordIter<'a> {
    src: &'a [u8],
    i: usize,
    bigram: bool,
}

impl<'a> WordIter<'a> {
    pub fn new(src: &'a [u8]) -> WordIter<'a> {
        WordIter { src, i: 0, bigram: false }
    }

    pub fn new_bigram(src: &'a [u8]) -> WordIter<'a> {
        WordIter { src, i: 0, bigram: true }
    }

    fn consume_extend(&mut self) {
        while self.i < self.src.len() {
            let (cp, len) = decode_at(self.src, self.i);
            if is_ignorable(class_of(cp)) {
                self.i += len;
            } else {
                break;
            }
        }
    }

    fn peek_significant(&self, j0: usize) -> Class {
        let mut j = j0;
        while j < self.src.len() {
            let (cp, len) = decode_at(self.src, j);
            let c = class_of(cp);
            if is_ignorable(c) {
                j += len;
                continue;
            }
            return c;
        }
        Class::Other
    }
}

impl Iterator for WordIter<'_> {
    type Item = Span;

    fn next(&mut self) -> Option<Span> {
        let src = self.src;
        while self.i < src.len() {
            let (cp, len) = decode_at(src, self.i);
            if is_word_start(class_of(cp)) {
                break;
            }
            self.i += len;
        }
        if self.i >= src.len() {
            return None;
        }
        let start = self.i;
        let (first_cp, first_len) = decode_at(src, self.i);
        let firstcls = class_of(first_cp);
        self.i += first_len;
        self.consume_extend();
        if firstcls == Class::Ideo {
            if self.bigram && self.i < src.len() {
                let (cp2, len2) = decode_at(src, self.i);
                if class_of(cp2) == Class::Ideo {
                    return Some(Span { start, end: self.i + len2 });
                }
            }
            return Some(Span { start, end: self.i });
        }
        let mut prev = firstcls;
        while self.i < src.len() {
            let (cp, len) = decode_at(src, self.i);
            let cls = class_of(cp);
            if is_ignorable(cls) {
                self.i += len;
                continue;
            }
            if joins_direct(prev, cls) {
                self.i += len;
                self.consume_extend();
                prev = cls;
                continue;
            }
            if is_mid(cls) {
                let after = self.peek_significant(self.i + len);
                if mid_joins(prev, cls, after) {
                    self.i += len;
                    self.consume_extend();
                    let (cp2, len2) = decode_at(src, self.i);
                    self.i += len2;
                    self.consume_extend();
                    prev = class_of(cp2);
                    continue;
                }
            }
            break;
        }
        Some(Span { start, end: self.i })
    }
}

// ---- sentences ---------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sb {
    Other,
    Cr,
    Lf,
    Sep,
    Sp,
    Extend,
    Format,
    Lower,
    Upper,
    Oletter,
    Numeric,
    Aterm,
    Scontinue,
    Sterm,
    Close,
}

fn sb_class(cp: u32) -> Sb {
    match cp {
        0x000D => return Sb::Cr,
        0x000A => return Sb::Lf,
        0x0085 | 0x2028 | 0x2029 => return Sb::Sep,
        0x0009 | 0x000B | 0x000C => return Sb::Sp,
        0x2E | 0x2024 | 0xFE52 | 0xFF0E => return Sb::Aterm,
        0x002C | 0x002D | 0x003A | 0x055D | 0x060C | 0x060D | 0x07F8 | 0x1802 | 0x1808 | 0x2013 | 0x2014 | 0x3001 | 0xFE50
        | 0xFE51 | 0xFE55 | 0xFF0C | 0xFF0D | 0xFF1A | 0xFF64 => return Sb::Scontinue,
        0x21 | 0x3F | 0x0589 | 0x061F | 0x06D4 | 0x0700 | 0x0701 | 0x0702 | 0x07F9 | 0x0964 | 0x0965 | 0x104A | 0x104B
        | 0x1362 | 0x1367 | 0x1368 | 0x166E | 0x1803 | 0x1809 | 0x1944 | 0x1945 | 0x1AA8 | 0x1AA9 | 0x1AAA | 0x1AAB
        | 0x1B5A | 0x1B5B | 0x1B5E | 0x1B5F | 0x1C3B | 0x1C3C | 0x1C7E | 0x1C7F | 0x203C | 0x203D | 0x2047 | 0x2048
        | 0x2049 | 0x2E2E | 0x2E3C | 0x3002 | 0xA60E | 0xA60F | 0xA6F3 | 0xA6F7 | 0xA9C8 | 0xA9C9 | 0xAA5D | 0xAA5E
        | 0xAA5F | 0xAAF0 | 0xAAF1 | 0xABEB | 0xFE56 | 0xFE57 | 0xFF01 | 0xFF1F | 0xFF61 => return Sb::Sterm,
        0x22 | 0x27 => return Sb::Close,
        _ => {}
    }
    if cp < 0x80 {
        let b = u8::try_from(cp).expect("below 0x80");
        if b.is_ascii_lowercase() {
            return Sb::Lower;
        }
        if b.is_ascii_uppercase() {
            return Sb::Upper;
        }
        if b.is_ascii_digit() {
            return Sb::Numeric;
        }
        if b == b' ' {
            return Sb::Sp;
        }
        return match b {
            b'(' | b')' | b'[' | b']' | b'{' | b'}' => Sb::Close,
            _ => Sb::Other,
        };
    }
    match unicode::category(i32::try_from(cp).expect("a codepoint below 2^21")) {
        unicode::CAT_LL => Sb::Lower,
        unicode::CAT_LU | unicode::CAT_LT => Sb::Upper,
        unicode::CAT_LO | unicode::CAT_LM | unicode::CAT_NL => Sb::Oletter,
        unicode::CAT_ND => Sb::Numeric,
        unicode::CAT_MN | unicode::CAT_MC | unicode::CAT_ME => Sb::Extend,
        unicode::CAT_CF => Sb::Format,
        unicode::CAT_ZS => Sb::Sp,
        unicode::CAT_PS | unicode::CAT_PE | unicode::CAT_PI | unicode::CAT_PF => Sb::Close,
        _ => Sb::Other,
    }
}

/// SB8: a lower-case letter follows before any letter of another kind or a terminator.
fn sb8_lookahead(src: &[u8], from: usize) -> bool {
    let mut j = from;
    while j < src.len() {
        let (cp, len) = decode_at(src, j);
        match sb_class(cp) {
            Sb::Oletter | Sb::Upper | Sb::Sep | Sb::Cr | Sb::Lf | Sb::Sterm | Sb::Aterm => return false,
            Sb::Lower => return true,
            _ => {}
        }
        j += len;
    }
    false
}

/// A run of 1 ASCII letter, or one of 17 abbreviations (any case), ends just before the dot at `dot_start`.
fn is_abbrev_before(src: &[u8], dot_start: usize) -> bool {
    let mut s = dot_start;
    let mut n = 0;
    while s > 0 && src[s - 1].is_ascii_alphabetic() {
        s -= 1;
        n += 1;
    }
    if n == 0 {
        return false;
    }
    if n == 1 {
        return true;
    }
    if n > 5 {
        return false;
    }
    let w: Vec<u8> = src[s..s + n].iter().map(|&c| ascii::lower(c)).collect();
    const ABBREVS: [&[u8]; 17] =
        [b"mr", b"mrs", b"ms", b"dr", b"prof", b"st", b"vs", b"etc", b"eg", b"ie", b"inc", b"ltd", b"no", b"fig", b"al", b"jr", b"sr"];
    ABBREVS.contains(&w.as_slice())
}

/// The sentences of a text, in order, each with its terminator, closing marks and trailing spaces.
pub struct SentenceIter<'a> {
    src: &'a [u8],
    i: usize,
}

impl<'a> SentenceIter<'a> {
    pub fn new(src: &'a [u8]) -> SentenceIter<'a> {
        SentenceIter { src, i: 0 }
    }
}

impl Iterator for SentenceIter<'_> {
    type Item = Span;

    fn next(&mut self) -> Option<Span> {
        let src = self.src;
        if self.i >= src.len() {
            return None;
        }
        let start = self.i;
        let mut i = self.i;
        let mut term = Sb::Other;
        let mut aterm_prev = Sb::Other;
        let mut term_pos = 0;
        let mut saw_close_sp = false;
        let mut prev = Sb::Sep;
        while i < src.len() {
            let (cp, len) = decode_at(src, i);
            let cls = sb_class(cp);
            if cls == Sb::Extend || cls == Sb::Format {
                i += len;
                continue;
            }
            if term != Sb::Other {
                if cls == Sb::Close || cls == Sb::Sp {
                    saw_close_sp = true;
                    prev = cls;
                    i += len;
                    continue;
                }
                if matches!(cls, Sb::Scontinue | Sb::Sterm | Sb::Aterm) {
                    if cls == Sb::Aterm {
                        term = Sb::Aterm;
                        aterm_prev = prev;
                        term_pos = i;
                        saw_close_sp = false;
                    } else if cls == Sb::Sterm {
                        term = Sb::Sterm;
                    }
                    prev = cls;
                    i += len;
                    continue;
                }
                if matches!(cls, Sb::Sep | Sb::Cr | Sb::Lf) {
                    i += len;
                    if cls == Sb::Cr && i < src.len() && src[i] == 0x0A {
                        i += 1;
                    }
                    self.i = i;
                    return Some(Span { start, end: i });
                }
                if term == Sb::Aterm && !saw_close_sp && cls == Sb::Numeric {
                    term = Sb::Other;
                    prev = cls;
                    i += len;
                    continue;
                }
                if term == Sb::Aterm && !saw_close_sp && cls == Sb::Upper && (aterm_prev == Sb::Upper || aterm_prev == Sb::Lower) {
                    term = Sb::Other;
                    prev = cls;
                    i += len;
                    continue;
                }
                if term == Sb::Aterm && sb8_lookahead(src, i) {
                    term = Sb::Other;
                    prev = cls;
                    i += len;
                    continue;
                }
                if term == Sb::Aterm && is_abbrev_before(src, term_pos) {
                    term = Sb::Other;
                    prev = cls;
                    i += len;
                    continue;
                }
                self.i = i;
                return Some(Span { start, end: i });
            }
            if matches!(cls, Sb::Sep | Sb::Cr | Sb::Lf) {
                i += len;
                if cls == Sb::Cr && i < src.len() && src[i] == 0x0A {
                    i += 1;
                }
                self.i = i;
                return Some(Span { start, end: i });
            }
            if cls == Sb::Aterm {
                term = Sb::Aterm;
                aterm_prev = prev;
                term_pos = i;
                saw_close_sp = false;
                prev = cls;
                i += len;
                continue;
            }
            if cls == Sb::Sterm {
                term = Sb::Sterm;
                saw_close_sp = false;
                prev = cls;
                i += len;
                continue;
            }
            prev = cls;
            i += len;
        }
        self.i = src.len();
        Some(Span { start, end: src.len() })
    }
}

/// The number of words of a text.
pub fn count_words(src: &[u8]) -> usize {
    WordIter::new(src).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<&str> {
        WordIter::new(s.as_bytes()).map(|sp| &s[sp.start..sp.end]).collect()
    }

    fn sentences(s: &str) -> Vec<&str> {
        SentenceIter::new(s.as_bytes()).map(|sp| &s[sp.start..sp.end]).collect()
    }

    #[test]
    fn words_join_across_apostrophes_and_decimal_points() {
        assert_eq!(words("Hello, world! It's 3.14 o'clock."), vec!["Hello", "world", "It's", "3.14", "o'clock"]);
        assert_eq!(words("snake_case and café"), vec!["snake_case", "and", "café"]);
        assert_eq!(words("日本語"), vec!["日", "本", "語"]);
        assert_eq!(count_words(b"  "), 0);
    }

    #[test]
    fn sentences_keep_their_terminators_and_skip_abbreviations() {
        assert_eq!(sentences("Mr. Smith went. He left."), vec!["Mr. Smith went. ", "He left."]);
        assert_eq!(sentences("One!Two?"), vec!["One!", "Two?"]);
        assert_eq!(sentences("a\r\nb"), vec!["a\r\n", "b"]);
    }

    #[test]
    fn unicode_layer() {
        assert_eq!(unicode::casefold("Straße".as_bytes()).unwrap(), b"strasse");
        assert_eq!(unicode::to_upper_str("ßa".as_bytes()), b"SSA");
        assert_eq!(unicode::to_title_str(b"hello wORLD"), b"Hello World");
        assert_eq!(unicode::grapheme_count("e\u{301}x".as_bytes()), 2);
        assert_eq!(unicode::cp_to_byte("aé b".as_bytes(), 3), 4);
        assert_eq!(unicode::byte_to_cp("aé b".as_bytes(), 3), -1);
        assert_eq!(unicode::numeric_value(0x0663), 3);
        assert_eq!(unicode::numeric_value(0x00BD), -1);
    }
}
