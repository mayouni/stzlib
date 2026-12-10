//! Part H of STRING-SPLIT-01: stemming, ported from `engine/src/string/stem.zig` and its bridges in
//! `ring_bridge_string.zig` (ring_StringStemmed, ring_StringStemWords, ring_StringStemWordsList) at stzlib 9f08c4dec.
//!
//! A word is reduced to its stem ("running" -> "run", French "chevaux" -> "cheval") by the vendored Snowball
//! libstemmer (engine/vendor/snowball, BSD, 25 languages in UTF-8), which build_c.rs builds as two static libraries:
//! the stemmers, then the runtime they call. Its functions are declared here by hand, as stem.zig declares its
//! externs; `unsafe` appears only at those calls and at the one read of the stem the C leaves in its env.
//!
//! The words are the UAX #29 words of word_break.rs; each is Unicode-lowercased (Snowball expects lowercase, accents
//! and Cyrillic included) and stemmed. `string_stemmed` stems the words in place and keeps every byte between them;
//! `string_stem_words` answers the stems joined by NUL bytes. The language is chosen by its name, case-insensitive
//! ASCII; an unknown or empty name is english.
//!
//! Differences from the Zig, in part H's report:
//! * a word is lowercased whatever its length: Zig lowers into a 256-byte buffer and, for a longer word (or one whose
//!   lowercase is longer), stems the word as it was written, uppercase included;
//! * the close function of each language is not declared: the Zig table names it and never calls it (one env per
//!   language lives as long as the process), and `str_stem_word`, which no bridge calls, is not carried.

use crate::core::{StzString, utf8_decode, utf8_seq_len};
use crate::word_break::WordIter;
use crate::{ascii, unicode};
use std::ffi::c_int;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

/// libstemmer's `struct SN_env` (vendor/snowball/runtime/api.h). Only `p` (the current string) and `l` (its length)
/// are read, after a stem; the C owns every field.
#[repr(C)]
struct SnEnv {
    p: *mut u8,
    _c: c_int,
    l: c_int,
    _lb: c_int,
    _bra: c_int,
    _ket: c_int,
    _s: *mut *mut u8,
    _i: *mut c_int,
    _b: *mut u8,
}

// The Snowball functions this file calls, from runtime/api.h and src_c/stem_UTF_8_<language>.h.
#[allow(non_snake_case)]
unsafe extern "C" {
    fn SN_set_current(z: *mut SnEnv, size: c_int, s: *const u8) -> c_int;

    fn arabic_UTF_8_create_env() -> *mut SnEnv;
    fn arabic_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn basque_UTF_8_create_env() -> *mut SnEnv;
    fn basque_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn catalan_UTF_8_create_env() -> *mut SnEnv;
    fn catalan_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn danish_UTF_8_create_env() -> *mut SnEnv;
    fn danish_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn dutch_UTF_8_create_env() -> *mut SnEnv;
    fn dutch_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn english_UTF_8_create_env() -> *mut SnEnv;
    fn english_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn finnish_UTF_8_create_env() -> *mut SnEnv;
    fn finnish_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn french_UTF_8_create_env() -> *mut SnEnv;
    fn french_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn german_UTF_8_create_env() -> *mut SnEnv;
    fn german_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn greek_UTF_8_create_env() -> *mut SnEnv;
    fn greek_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn hindi_UTF_8_create_env() -> *mut SnEnv;
    fn hindi_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn hungarian_UTF_8_create_env() -> *mut SnEnv;
    fn hungarian_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn indonesian_UTF_8_create_env() -> *mut SnEnv;
    fn indonesian_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn irish_UTF_8_create_env() -> *mut SnEnv;
    fn irish_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn italian_UTF_8_create_env() -> *mut SnEnv;
    fn italian_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn lithuanian_UTF_8_create_env() -> *mut SnEnv;
    fn lithuanian_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn nepali_UTF_8_create_env() -> *mut SnEnv;
    fn nepali_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn norwegian_UTF_8_create_env() -> *mut SnEnv;
    fn norwegian_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn portuguese_UTF_8_create_env() -> *mut SnEnv;
    fn portuguese_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn romanian_UTF_8_create_env() -> *mut SnEnv;
    fn romanian_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn russian_UTF_8_create_env() -> *mut SnEnv;
    fn russian_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn spanish_UTF_8_create_env() -> *mut SnEnv;
    fn spanish_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn swedish_UTF_8_create_env() -> *mut SnEnv;
    fn swedish_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn tamil_UTF_8_create_env() -> *mut SnEnv;
    fn tamil_UTF_8_stem(z: *mut SnEnv) -> c_int;
    fn turkish_UTF_8_create_env() -> *mut SnEnv;
    fn turkish_UTF_8_stem(z: *mut SnEnv) -> c_int;
}

type CreateFn = unsafe extern "C" fn() -> *mut SnEnv;
type StemFn = unsafe extern "C" fn(*mut SnEnv) -> c_int;

struct LangEntry {
    name: &'static [u8],
    create: CreateFn,
    stem: StemFn,
}

const LANG_COUNT: usize = 25;

/// stem.zig's `langs`, in its order: english first, so index 0 is the default.
static LANGS: [LangEntry; LANG_COUNT] = [
    LangEntry { name: b"english", create: english_UTF_8_create_env, stem: english_UTF_8_stem },
    LangEntry { name: b"arabic", create: arabic_UTF_8_create_env, stem: arabic_UTF_8_stem },
    LangEntry { name: b"basque", create: basque_UTF_8_create_env, stem: basque_UTF_8_stem },
    LangEntry { name: b"catalan", create: catalan_UTF_8_create_env, stem: catalan_UTF_8_stem },
    LangEntry { name: b"danish", create: danish_UTF_8_create_env, stem: danish_UTF_8_stem },
    LangEntry { name: b"dutch", create: dutch_UTF_8_create_env, stem: dutch_UTF_8_stem },
    LangEntry { name: b"finnish", create: finnish_UTF_8_create_env, stem: finnish_UTF_8_stem },
    LangEntry { name: b"french", create: french_UTF_8_create_env, stem: french_UTF_8_stem },
    LangEntry { name: b"german", create: german_UTF_8_create_env, stem: german_UTF_8_stem },
    LangEntry { name: b"greek", create: greek_UTF_8_create_env, stem: greek_UTF_8_stem },
    LangEntry { name: b"hindi", create: hindi_UTF_8_create_env, stem: hindi_UTF_8_stem },
    LangEntry { name: b"hungarian", create: hungarian_UTF_8_create_env, stem: hungarian_UTF_8_stem },
    LangEntry { name: b"indonesian", create: indonesian_UTF_8_create_env, stem: indonesian_UTF_8_stem },
    LangEntry { name: b"irish", create: irish_UTF_8_create_env, stem: irish_UTF_8_stem },
    LangEntry { name: b"italian", create: italian_UTF_8_create_env, stem: italian_UTF_8_stem },
    LangEntry { name: b"lithuanian", create: lithuanian_UTF_8_create_env, stem: lithuanian_UTF_8_stem },
    LangEntry { name: b"nepali", create: nepali_UTF_8_create_env, stem: nepali_UTF_8_stem },
    LangEntry { name: b"norwegian", create: norwegian_UTF_8_create_env, stem: norwegian_UTF_8_stem },
    LangEntry { name: b"portuguese", create: portuguese_UTF_8_create_env, stem: portuguese_UTF_8_stem },
    LangEntry { name: b"romanian", create: romanian_UTF_8_create_env, stem: romanian_UTF_8_stem },
    LangEntry { name: b"russian", create: russian_UTF_8_create_env, stem: russian_UTF_8_stem },
    LangEntry { name: b"spanish", create: spanish_UTF_8_create_env, stem: spanish_UTF_8_stem },
    LangEntry { name: b"swedish", create: swedish_UTF_8_create_env, stem: swedish_UTF_8_stem },
    LangEntry { name: b"tamil", create: tamil_UTF_8_create_env, stem: tamil_UTF_8_stem },
    LangEntry { name: b"turkish", create: turkish_UTF_8_create_env, stem: turkish_UTF_8_stem },
];

/// One reusable env per language, made on its first use and kept for the life of the process (Zig's file-level
/// `var envs`). The lock is held for a whole call, so two threads never stem in one env at once.
static ENVS: Mutex<[AtomicPtr<SnEnv>; LANG_COUNT]> = Mutex::new([const { AtomicPtr::new(null_mut()) }; LANG_COUNT]);

/// The language index of `name` (case-insensitive ASCII); 0 (english) when unknown or empty.
fn lang_index(name: &[u8]) -> usize {
    if name.is_empty() {
        return 0;
    }
    // ascii::eql_ignore_case lowers the first side only: the table's names are already lowercase, as in Zig
    LANGS.iter().position(|l| ascii::eql_ignore_case(name, l.name)).unwrap_or(0)
}

/// `word` Unicode-lowercased, as stem.zig's lowerInto walks it: an ASCII byte lowered; a byte that leads no sequence
/// dropped; a sequence cut by the end ends the walk; a sequence that is not one valid codepoint dropped whole; a
/// codepoint lowered by utf8proc. Whole at any length (Zig: the word as written past its 256-byte buffer).
fn lower_into(word: &[u8]) -> Vec<u8> {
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
        push_lowered(cp, &mut out);
        i += cl;
    }
    out
}

/// Appends the UTF-8 bytes of a valid codepoint's lowercase (utf8proc_tolower); nothing where Zig's utf8Encode
/// refuses it (a surrogate, or past U+10FFFF).
fn push_lowered(cp: u32, out: &mut Vec<u8>) {
    let lc = unicode::to_lower(i32::try_from(cp).expect("a decoded codepoint is below 0x110000"));
    // Zig's @intCast to u21 stops the host on a value outside 0..2^21; the same check, which the seam refuses
    let lc = u32::try_from(lc).ok().filter(|&v| v < 1 << 21).expect("utf8proc's lowercase fits a u21");
    if let Some(c) = char::from_u32(lc) {
        let mut tmp = [0u8; 4];
        out.extend_from_slice(c.encode_utf8(&mut tmp).as_bytes());
    }
}

/// Stems `word` in language `li`, appending the stem to `out`; the word unchanged when Snowball cannot stem it.
fn stem_into(word: &[u8], out: &mut Vec<u8>, li: usize, envs: &[AtomicPtr<SnEnv>; LANG_COUNT]) {
    if word.is_empty() {
        return;
    }
    let lang = &LANGS[li];
    let slot = &envs[li];
    let mut z = slot.load(Ordering::Relaxed);
    if z.is_null() {
        // SAFETY: a create function of the Snowball C this crate links: it takes nothing and answers a new env, or
        // null when it cannot allocate one.
        z = unsafe { (lang.create)() };
        slot.store(z, Ordering::Relaxed);
    }
    if z.is_null() {
        out.extend_from_slice(word);
        return;
    }
    let w = lower_into(word);
    // Zig's @intCast of the length to c_int stops the host past 2^31 - 1 bytes; the same check, which the seam refuses
    let size = c_int::try_from(w.len()).expect("a word of at most 2^31 - 1 bytes");
    // SAFETY: z is a live env of this language (made above, never closed, used under the ENVS lock only);
    // SN_set_current copies `size` bytes from w, which holds them.
    if unsafe { SN_set_current(z, size, w.as_ptr()) } < 0 {
        out.extend_from_slice(word);
        return;
    }
    // SAFETY: z is the live env SN_set_current just filled, and stem is this language's stemmer.
    if unsafe { (lang.stem)(z) } < 0 {
        out.extend_from_slice(word);
        return;
    }
    // SAFETY: z points at the env the C owns; after a stem its p holds the l bytes of the stem.
    let (p, l) = unsafe { ((*z).p, (*z).l) };
    // Zig's @intCast of l to usize stops the host on a negative length; the same check
    let n = usize::try_from(l).expect("Snowball answers a length of 0 or more");
    if n == 0 || p.is_null() {
        return;
    }
    // SAFETY: p points at n bytes the C wrote, which stay unchanged until this env is used again, after this copy.
    out.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
}

/// The envs, the lock taken back when a refused call poisoned it.
fn envs() -> std::sync::MutexGuard<'static, [AtomicPtr<SnEnv>; LANG_COUNT]> {
    ENVS.lock().unwrap_or_else(|e| e.into_inner())
}

/// stem.zig's str_stem_text: the text rebuilt with each word replaced by its stem, the bytes between words verbatim.
fn stem_text(h: Option<&StzString>, lang: &[u8]) -> Vec<u8> {
    let mut result = Vec::new();
    let Some(s) = h else { return result };
    let li = lang_index(lang);
    let src = s.slice();
    let envs = envs();
    let mut last = 0;
    for span in WordIter::new(&src) {
        result.extend_from_slice(&src[last..span.start]);
        stem_into(&src[span.start..span.end], &mut result, li, &envs);
        last = span.end;
    }
    result.extend_from_slice(&src[last..]);
    result
}

/// stzenginestringstemmed (ring_StringStemmed, which calls Zig's str_stem_text): a new string, the words stemmed in
/// place; an empty string for the null handle.
pub fn string_stemmed(h: Option<&StzString>, lang: &[u8]) -> Option<StzString> {
    Some(StzString::from_vec(stem_text(h, lang)))
}

/// stzenginestringstemwords (ring_StringStemWords): a new string, the stems joined by NUL bytes.
pub fn string_stem_words(h: Option<&StzString>, lang: &[u8]) -> Option<StzString> {
    str_stem_words(h, lang)
}

/// `str_stem_words`, which the list native stzenginestringstemwordslist calls (its items joined by NUL bytes, as the Zig answers them)
pub fn str_stem_words(h: Option<&StzString>, lang: &[u8]) -> Option<StzString> {
    let mut result = Vec::new();
    let Some(s) = h else { return Some(StzString::from_vec(result)) };
    let li = lang_index(lang);
    let src = s.slice();
    let envs = envs();
    let mut first = true;
    for span in WordIter::new(&src) {
        if !first {
            result.push(0);
        }
        stem_into(&src[span.start..span.end], &mut result, li, &envs);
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

    // stem.zig: test "stem english in place preserves separators"
    #[test]
    fn stem_english_in_place_preserves_separators() {
        assert_eq!(text(string_stemmed(Some(&s("the runners are running")), b"english")), "the runner are run");
    }

    // stem.zig: test "unknown language falls back to english"
    #[test]
    fn unknown_language_falls_back_to_english() {
        assert_eq!(text(string_stemmed(Some(&s("running")), b"klingon")), "run");
    }
}
