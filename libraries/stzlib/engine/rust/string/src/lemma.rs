//! Part H of STRING-SPLIT-01: lemmatization, ported from `engine/src/string/lemma.zig` and its bridges in
//! `ring_bridge_string.zig` (ring_StringLemmatized, ring_StringLemmatizeWordsList, ring_StringArabicAlefRepaired,
//! ring_StringIsKnownWord) at stzlib 9f08c4dec.
//!
//! A word is reduced to its dictionary form ("mice" -> "mouse", French "chevaux" -> "cheval") by the vendored lemma
//! lists (michmech/lemmatization-lists, ODbL; Arabic from UD-PADT -- engine/src/string/data/NOTICE), compiled in as
//! lemma.zig embeds them. Per language: the exact lookup form -> lemma; for English also a regular-suffix fallback
//! accepted only when it lands on a known lemma; else the word as written. The lookup key is Unicode-lowercased with
//! the Arabic diacritics and the tatweel dropped. Each language's maps are built on first use, once for the process
//! (Zig's file-level `var g_maps`), in a `OnceLock`.
//!
//! The lists are lines `lemma<TAB>form`; a form listed under several lemmas resolves to the LAST row, because Zig's
//! `put` overwrites and the files are sorted by lemma ("better" -> "well", "worse" -> "wrong": lemma.zig pins it).
//!
//! Differences from the Zig, in part H's report: the lookup key and the candidates are built whole at any length,
//! where Zig lowers into a 128-byte buffer (160 for IsKnownWord and the alef repair) and looks the word up as written
//! when the LOWERCASED key overflows it, and drops a fallback candidate past 160 bytes. No answer differs: a key that
//! long is longer than every entry of the three lists (the longest line is 54 bytes), so it is found in neither, and
//! the marks dropped from a key never count against the buffer. `str_lemmatize_word`, which no bridge calls, is not
//! carried; `str_lemmatize_text` is `string_lemmatized`.

use crate::ascii;
use crate::core::{StzString, utf8_decode, utf8_seq_len};
use crate::unicode;
use crate::word_break::WordIter;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const LEMMA_EN_DATA: &[u8] = include_bytes!("../../../src/string/data/lemmatization-en.txt");
const LEMMA_FR_DATA: &[u8] = include_bytes!("../../../src/string/data/lemmatization-fr.txt");
const LEMMA_AR_DATA: &[u8] = include_bytes!("../../../src/string/data/lemmatization-ar.txt");

struct Lang {
    name: &'static [u8],
    data: &'static [u8],
    /// apply the English regular-suffix fallback
    rules: bool,
}

const LANG_COUNT: usize = 3;

/// lemma.zig's `langs`, in its order: english first, so index 0 is the default.
static LANGS: [Lang; LANG_COUNT] = [
    Lang { name: b"english", data: LEMMA_EN_DATA, rules: true },
    Lang { name: b"french", data: LEMMA_FR_DATA, rules: false },
    // Arabic: UD-PADT-derived, diacritics stripped (NOTICE)
    Lang { name: b"arabic", data: LEMMA_AR_DATA, rules: false },
];

const AR_LANG: usize = 2;

/// Arabic diacritics and the tatweel, dropped from the lookup key so undiacritized input matches the (stripped)
/// Arabic list.
fn is_arabic_diacritic(cp: u32) -> bool {
    cp == 0x0640 || (0x064B..=0x065F).contains(&cp) || cp == 0x0670
}

/// One language's maps: form -> lemma, and the set of lemmas (the fallback's validation list).
struct Maps {
    f2l: HashMap<&'static [u8], &'static [u8]>,
    lemmas: HashSet<&'static [u8]>,
}

static MAPS: [OnceLock<Maps>; LANG_COUNT] = [const { OnceLock::new() }; LANG_COUNT];

/// lemma.zig's buildLang: every line `lemma<TAB>form` (a trailing CR trimmed; a line with no tab, or an empty side,
/// skipped), the last row of a form winning.
fn build_lang(li: usize) -> Maps {
    let mut f2l = HashMap::new();
    let mut lemmas = HashSet::new();
    for raw in LANGS[li].data.split(|&b| b == b'\n') {
        let mut line = raw;
        while let [rest @ .., b'\r'] = line {
            line = rest;
        }
        let Some(tab) = line.iter().position(|&b| b == b'\t') else { continue };
        let lemma = &line[..tab];
        let form = &line[tab + 1..];
        if lemma.is_empty() || form.is_empty() {
            continue;
        }
        f2l.insert(form, lemma);
        lemmas.insert(lemma);
    }
    Maps { f2l, lemmas }
}

fn maps(li: usize) -> &'static Maps {
    MAPS[li].get_or_init(|| build_lang(li))
}

/// The language index of `name` (case-insensitive ASCII, at most 16 bytes); 0 (english) when unknown.
fn lang_index(name: &[u8]) -> usize {
    if name.is_empty() || name.len() > 16 {
        return 0;
    }
    LANGS.iter().position(|l| ascii::eql_ignore_case(name, l.name)).unwrap_or(0)
}

/// `word` Unicode-lowercased, as lemma.zig's lowerUnicode walks it: an ASCII byte lowered; a byte that leads no
/// sequence dropped; a sequence cut by the end ends the walk; a sequence that is not one valid codepoint dropped
/// whole; an Arabic diacritic or the tatweel dropped; a codepoint lowered by utf8proc. Whole at any length.
fn lower_unicode(word: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(word.len());
    let mut i = 0;
    while i < word.len() {
        let b = word[i];
        if b < 0x80 {
            out.push(ascii::lower(b));
            i += 1;
            continue;
        }
        let Some(cl) = utf8_seq_len(b) else {
            i += 1;
            continue;
        };
        if i + cl > word.len() {
            break;
        }
        let Some(cp) = utf8_decode(&word[i..i + cl]) else {
            i += cl;
            continue;
        };
        if is_arabic_diacritic(cp) {
            i += cl;
            continue;
        }
        let lc = unicode::to_lower(i32::try_from(cp).expect("a decoded codepoint is below 0x110000"));
        // Zig's @intCast to u21 stops the host on a value outside 0..2^21; the same check, which the seam refuses
        let lc = u32::try_from(lc).ok().filter(|&v| v < 1 << 21).expect("utf8proc's lowercase fits a u21");
        // Zig's utf8Encode refuses a surrogate or a value past U+10FFFF, and the codepoint is skipped
        if let Some(c) = char::from_u32(lc) {
            let mut tmp = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
        }
        i += cl;
    }
    out
}

/// `base` + `suffix` when that is a known lemma.
fn try_candidate(base: &[u8], suffix: &[u8], lemmas: &HashSet<&'static [u8]>) -> Option<Vec<u8>> {
    let mut cand = Vec::with_capacity(base.len() + suffix.len());
    cand.extend_from_slice(base);
    cand.extend_from_slice(suffix);
    if lemmas.contains(cand.as_slice()) { Some(cand) } else { None }
}

/// lemma.zig's ruleFallback: the English regular-inflection rules, in its order; the first candidate that is a known
/// lemma.
fn rule_fallback(w: &[u8], lemmas: &HashSet<&'static [u8]>) -> Option<Vec<u8>> {
    let n = w.len();
    if n > 4 && w.ends_with(b"ies") {
        if let Some(c) = try_candidate(&w[..n - 3], b"y", lemmas) {
            return Some(c);
        }
    }
    if n > 3 && w.ends_with(b"es") {
        if let Some(c) = try_candidate(&w[..n - 2], b"", lemmas) {
            return Some(c);
        }
        if let Some(c) = try_candidate(&w[..n - 1], b"", lemmas) {
            return Some(c);
        }
    }
    if n > 2 && w[n - 1] == b's' && w[n - 2] != b's' {
        if let Some(c) = try_candidate(&w[..n - 1], b"", lemmas) {
            return Some(c);
        }
    }
    if n > 3 && w.ends_with(b"ed") {
        if let Some(c) = try_candidate(&w[..n - 1], b"", lemmas) {
            return Some(c);
        }
        if let Some(c) = try_candidate(&w[..n - 2], b"", lemmas) {
            return Some(c);
        }
        if n > 4 && w[n - 3] == w[n - 4] {
            if let Some(c) = try_candidate(&w[..n - 3], b"", lemmas) {
                return Some(c);
            }
        }
    }
    if n > 4 && w.ends_with(b"ing") {
        if let Some(c) = try_candidate(&w[..n - 3], b"e", lemmas) {
            return Some(c);
        }
        if let Some(c) = try_candidate(&w[..n - 3], b"", lemmas) {
            return Some(c);
        }
        if n > 5 && w[n - 4] == w[n - 5] {
            if let Some(c) = try_candidate(&w[..n - 4], b"", lemmas) {
                return Some(c);
            }
        }
    }
    if n > 3 && w.ends_with(b"er") {
        if let Some(c) = try_candidate(&w[..n - 2], b"", lemmas) {
            return Some(c);
        }
        if let Some(c) = try_candidate(&w[..n - 1], b"", lemmas) {
            return Some(c);
        }
    }
    if n > 4 && w.ends_with(b"est") {
        if let Some(c) = try_candidate(&w[..n - 3], b"", lemmas) {
            return Some(c);
        }
        if let Some(c) = try_candidate(&w[..n - 2], b"", lemmas) {
            return Some(c);
        }
    }
    None
}

/// lemma.zig's lemmatizeInto: the lemma of `word` appended to `out` -- the list's, else the fallback's (English),
/// else the word as written.
fn lemmatize_into(word: &[u8], out: &mut Vec<u8>, li: usize) {
    if word.is_empty() {
        return;
    }
    let m = maps(li);
    let key = lower_unicode(word);
    if let Some(lemma) = m.f2l.get(key.as_slice()) {
        out.extend_from_slice(lemma);
        return;
    }
    if LANGS[li].rules {
        if let Some(cand) = rule_fallback(&key, &m.lemmas) {
            out.extend_from_slice(&cand);
            return;
        }
    }
    out.extend_from_slice(word);
}

/// lemma.zig's str_lemmatize_text: the text rebuilt with each word replaced by its lemma, the bytes between words
/// verbatim.
fn lemmatize_text(h: Option<&StzString>, lang: &[u8]) -> Vec<u8> {
    let mut result = Vec::new();
    let Some(s) = h else { return result };
    let li = lang_index(lang);
    let src = s.slice();
    let mut last = 0;
    for span in WordIter::new(&src) {
        result.extend_from_slice(&src[last..span.start]);
        lemmatize_into(&src[span.start..span.end], &mut result, li);
        last = span.end;
    }
    result.extend_from_slice(&src[last..]);
    result
}

/// stzenginestringlemmatized (ring_StringLemmatized, which calls Zig's str_lemmatize_text): a new string, the words
/// lemmatized in place; an empty string for the null handle.
pub fn string_lemmatized(h: Option<&StzString>, lang: &[u8]) -> Option<StzString> {
    Some(StzString::from_vec(lemmatize_text(h, lang)))
}

/// lemma.zig's isKnownWord: whether `word` is a form or a lemma of the list of `lang` ("english", "french", "arabic",
/// exactly), lowercased as for lemmatizing; None when the language has no list.
fn is_known_word(word: &[u8], lang: &[u8]) -> Option<bool> {
    let li = LANGS.iter().rposition(|l| l.name == lang)?;
    let m = maps(li);
    let key = lower_unicode(word);
    Some(m.f2l.contains_key(key.as_slice()) || m.lemmas.contains(key.as_slice()))
}

/// stzenginestringisknownword (ring_StringIsKnownWord): 1 when the list of language `l` has `w` as a form or a lemma,
/// 0 when it does not, -1 when the language has no list.
pub fn string_is_known_word(w: &[u8], l: &[u8]) -> i32 {
    match is_known_word(w, l) {
        None => -1,
        Some(true) => 1,
        Some(false) => 0,
    }
}

// ---- the alef family in Arabic OCR ---------------------------------------------------------------------------------------
//
// A recogniser confuses the four alefs -- bare (U+0627), hamza above (U+0623), hamza below (U+0625), madda (U+0622) --
// which differ by a mark a few pixels wide. A word the list does NOT know is tried with each of its alefs swapped for
// each other one, and taken in the one spelling the list knows, when there is exactly one. A known word is never
// touched, nor one whose swaps the list knows in two spellings or in none.

const ALEFS: [u32; 4] = [0x0627, 0x0623, 0x0625, 0x0622];

fn known_arabic(m: &Maps, key: &[u8]) -> bool {
    m.f2l.contains_key(key) || m.lemmas.contains(key)
}

/// lemma.zig's appendAlefRepaired.
fn append_alef_repaired(out: &mut Vec<u8>, word: &[u8], m: &Maps) {
    let key = lower_unicode(word);
    if key.is_empty() || known_arabic(m, &key) {
        out.extend_from_slice(word);
        return;
    }
    let mut found: Option<Vec<u8>> = None;
    let mut n_found: usize = 0;
    let mut i = 0;
    while i < word.len() {
        let cl = utf8_seq_len(word[i]).unwrap_or(1);
        if i + cl > word.len() {
            break;
        }
        let cp = utf8_decode(&word[i..i + cl]).unwrap_or(0);
        if ALEFS.contains(&cp) {
            for &alt in &ALEFS {
                if alt == cp {
                    continue;
                }
                let Some(c) = char::from_u32(alt) else { continue };
                let mut tmp = [0u8; 4];
                let cand = [&word[..i], c.encode_utf8(&mut tmp).as_bytes(), &word[i + cl..]].concat();
                // Zig counts a known candidate unless it equals the one already found
                if known_arabic(m, &lower_unicode(&cand)) && found.as_deref() != Some(cand.as_slice()) {
                    n_found += 1;
                    found = Some(cand);
                }
            }
        }
        i += cl;
    }
    match (n_found, &found) {
        (1, Some(f)) => out.extend_from_slice(f),
        _ => out.extend_from_slice(word),
    }
}

/// stzenginestringarabicalefrepaired (ring_StringArabicAlefRepaired): `s` with each Arabic word the list does not
/// know spelt with the one alef the list knows it by; the bytes between words verbatim.
pub fn string_arabic_alef_repaired(s: &[u8]) -> Vec<u8> {
    let m = maps(AR_LANG);
    let mut out = Vec::with_capacity(s.len());
    let mut last = 0;
    for span in WordIter::new(s) {
        out.extend_from_slice(&s[last..span.start]);
        append_alef_repaired(&mut out, &s[span.start..span.end], m);
        last = span.end;
    }
    out.extend_from_slice(&s[last..]);
    out
}

/// `str_lemmatize_words`, which the list native stzenginestringlemmatizewordslist calls (its items joined by NUL bytes, as the Zig answers them)
pub fn str_lemmatize_words(h: Option<&StzString>, lang: &[u8]) -> Option<StzString> {
    let mut result = Vec::new();
    let Some(s) = h else { return Some(StzString::from_vec(result)) };
    let li = lang_index(lang);
    let src = s.slice();
    let mut first = true;
    for span in WordIter::new(&src) {
        if !first {
            result.push(0);
        }
        lemmatize_into(&src[span.start..span.end], &mut result, li);
        first = false;
    }
    Some(StzString::from_vec(result))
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

    fn repaired(t: &str) -> String {
        String::from_utf8(string_arabic_alef_repaired(t.as_bytes())).expect("UTF-8")
    }

    // lemma.zig: test "arabic alef repair: an unknown spelling takes the one alef the list knows"
    #[test]
    fn arabic_alef_repair_takes_the_one_alef_the_list_knows() {
        assert_eq!(repaired("٣. التأكل وسوء الصيانة"), "٣. التآكل وسوء الصيانة");
        assert_eq!(repaired("التاكل"), "التآكل");
        assert_eq!(repaired("الأمان"), "الأمان");
    }

    // lemma.zig: test "lemmatize english irregulars in place"
    #[test]
    fn lemmatize_english_irregulars_in_place() {
        assert_eq!(text(string_lemmatized(Some(&s("the mice were running")), b"english")), "the mouse be run");
    }

    // lemma.zig: test "lemmatize: an ambiguous form resolves by the map tie-break, not by grammar"
    #[test]
    fn an_ambiguous_form_resolves_by_the_map_tie_break() {
        assert_eq!(text(string_lemmatized(Some(&s("better")), b"english")), "well");
        assert_eq!(text(string_lemmatized(Some(&s("worse")), b"english")), "wrong");
    }
}
