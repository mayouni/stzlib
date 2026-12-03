//! Part E of STRING-SPLIT-01: the transform functions of the string group -- the case conversions, the named cases
//! (camel, snake, kebab, Pascal, sentence, alternating, title, Spongebob, dot, path, constant), the dotless skeleton
//! and the group insert -- ported from `engine/src/string/transform.zig` and their bridges in `ring_bridge_string.zig`
//! at stzlib 9f08c4dec, function for function.
//!
//! Every function answers a NEW string (`optional`): Zig's null is the null handle 0. Which answer no string gives
//! differs by function, as in Zig: upper, lower, title, foldcase, camel, snake and kebab answer an empty string; the
//! others answer the null handle. Pascal, capitalizewords, sentence and alternating make their empty answer with
//! `str_from`, which clears the error state; swapcase does so for each letter it converts, and capitalizefirst and
//! decapitalizefirst fall back to `str_from` of the whole text when its first codepoint cannot be read (the null
//! handle and error 2, invalid UTF-8, for a text that is not UTF-8).
//!
//! Differences from the Zig column: upper, lower and title case convert into a buffer of four bytes per input byte in
//! Zig, which holds every mapping utf8proc and SpecialCasing make, so the whole text here (unicode::to_*_str) is the
//! same text; groupinsert counts its codepoints two ways, which disagree on a text that is not UTF-8 and underflow in
//! Zig (a stop of the host), and here the call is refused.

use crate::core::{self, StzString, decode_codepoint, utf8_decode, utf8_seq_len};
use crate::inspect::{cp_i32, decode_at, lead_fits, len_or_1};
use crate::unicode;

/// std.unicode.utf8Encode of a codepoint: None for a surrogate or a value past U+10FFFF (Zig's error), and for a
/// negative value, which no caller here passes.
fn encode_cp(cp: i32) -> Option<Vec<u8>> {
    let c = char::from_u32(u32::try_from(cp).ok()?)?;
    let mut buf = [0u8; 4];
    Some(c.encode_utf8(&mut buf).as_bytes().to_vec())
}

/// stzenginestringtoupper (ring_StringToUpper): a new string in upper case -- ASCII letters byte by byte when the
/// text is ASCII, else every codepoint through utf8proc and SpecialCasing (ß becomes SS). An empty string for no
/// string.
pub fn string_to_upper(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return core::str_new() };
    let src = s.slice();
    if src.is_empty() {
        return core::str_new();
    }
    if s.is_ascii() {
        let mut out = vec![0u8; src.len()];
        core::ascii_case_into(&src, &mut out, true);
        return Some(StzString::from_vec(out));
    }
    Some(StzString::from_vec(unicode::to_upper_str(&src)))
}

/// stzenginestringtolower (ring_StringToLower): a new string in lower case, as toupper (İ becomes i and a combining
/// dot).
pub fn string_to_lower(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return core::str_new() };
    let src = s.slice();
    if src.is_empty() {
        return core::str_new();
    }
    if s.is_ascii() {
        let mut out = vec![0u8; src.len()];
        core::ascii_case_into(&src, &mut out, false);
        return Some(StzString::from_vec(out));
    }
    Some(StzString::from_vec(unicode::to_lower_str(&src)))
}

/// stzenginestringfoldcase (ring_StringFoldcase): a new string of the full Unicode case fold (ß becomes ss); an empty
/// string for no string, an empty text, or a text utf8proc refuses.
pub fn string_foldcase(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return core::str_new() };
    let src = s.slice();
    if src.is_empty() {
        return core::str_new();
    }
    match core::casefold_alloc(&src) {
        Some(folded) => Some(StzString::from_vec(folded)),
        None => core::str_new(),
    }
}

/// stzenginestringtotitle (ring_StringToTitle): a new string with each word's first letter in title case and its other
/// letters in lower case; a word starts after a codepoint that is neither a letter nor a digit. An empty string for no
/// string.
pub fn string_to_title(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return core::str_new() };
    let src = s.slice();
    Some(StzString::from_vec(unicode::to_title_str(&src)))
}

/// stzenginestringswapcase (ring_StringSwapCase): a new string with each upper case codepoint lowered and each lower
/// case one raised (each through tolower / toupper of its own one-codepoint string), the rest as they are.
pub fn string_swap_case(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let cp_len = len_or_1(bytes[i]);
        let cp_end = (i + cp_len).min(bytes.len());
        let cp_val = decode_codepoint(&bytes, i, cp_len);
        let convert: Option<fn(Option<&StzString>) -> Option<StzString>> = if unicode::is_upper(cp_val) != 0 {
            Some(string_to_lower)
        } else if unicode::is_lower(cp_val) != 0 {
            Some(string_to_upper)
        } else {
            None
        };
        match convert {
            Some(f) => {
                // Zig makes the codepoint a string with str_from (which sets the error state) and drops a codepoint
                // that is not UTF-8
                let Some(tmp) = core::str_from(&bytes[i..cp_end]) else {
                    i += cp_len;
                    continue;
                };
                if let Some(c) = f(Some(&tmp)) {
                    out.extend_from_slice(&c.slice());
                }
            }
            None => out.extend_from_slice(&bytes[i..cp_end]),
        }
        i += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// capitalizefirst and decapitalizefirst: the first codepoint, when it is an ASCII letter of the range `from`, raised
/// (`to_upper`) or lowered by 32 in the ASCII table; the rest as it is.
fn first_ascii_case(h: Option<&StzString>, from: std::ops::RangeInclusive<u8>, to_upper: bool) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    if buf.is_empty() {
        return core::str_new();
    }
    let Some(first_len) = utf8_seq_len(buf[0]) else { return core::str_from(&buf) };
    if first_len > buf.len() {
        return core::str_from(&buf);
    }
    let Some(first_cp) = utf8_decode(&buf[..first_len]) else { return core::str_from(&buf) };
    let mut out: Vec<u8> = Vec::with_capacity(buf.len());
    match u8::try_from(first_cp) {
        Ok(b) if from.contains(&b) => out.push(if to_upper { b - 32 } else { b + 32 }),
        _ => out.extend_from_slice(&buf[..first_len]),
    }
    out.extend_from_slice(&buf[first_len..]);
    Some(StzString::from_vec(out))
}

/// stzenginestringcapitalizefirst (ring_StringCapitalizeFirst): a new string whose first codepoint, an ASCII a to z,
/// is raised; an empty string for an empty text; the null handle (and error 2) when the first codepoint cannot be read.
pub fn string_capitalize_first(h: Option<&StzString>) -> Option<StzString> {
    first_ascii_case(h, b'a'..=b'z', true)
}

/// stzenginestringdecapitalizefirst (ring_StringDecapitalizeFirst): a new string whose first codepoint, an ASCII A to
/// Z, is lowered; as capitalizefirst otherwise.
pub fn string_decapitalize_first(h: Option<&StzString>) -> Option<StzString> {
    first_ascii_case(h, b'A'..=b'Z', false)
}

/// stzenginestringtocamelcase (ring_StringToCamelCase): space, _, - and tab are dropped and raise the next codepoint;
/// the first codepoint that is not one of them is lowered (and leaves the raise pending, as Zig does: " ab" gives
/// "aB"); the others are kept as written. The walk ends at the first codepoint it cannot read or encode.
pub fn string_to_camel_case(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return core::str_new() };
    let src = s.slice();
    if src.is_empty() {
        return core::str_new();
    }
    let mut out: Vec<u8> = Vec::new();
    let mut capitalize_next = false;
    let mut first = true;
    let mut off = 0;
    while off < src.len() {
        let Some((cp, cp_len)) = decode_at(&src, off) else { break };
        if cp == 0x20 || cp == 0x5F || cp == 0x2D || cp == 0x09 {
            capitalize_next = true;
        } else if first {
            let Some(e) = encode_cp(unicode::to_lower(cp_i32(cp))) else { break };
            out.extend_from_slice(&e);
            first = false;
        } else if capitalize_next {
            let Some(e) = encode_cp(unicode::to_upper(cp_i32(cp))) else { break };
            out.extend_from_slice(&e);
            capitalize_next = false;
        } else {
            out.extend_from_slice(&src[off..off + cp_len]);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// snake and kebab case: `seps` become `joint`; an upper case codepoint is lowered, after a `joint` when the codepoint
/// before it was lower case.
fn joined_lower(h: Option<&StzString>, seps: [u32; 3], joint: u8) -> Option<StzString> {
    let Some(s) = h else { return core::str_new() };
    let src = s.slice();
    if src.is_empty() {
        return core::str_new();
    }
    let mut out: Vec<u8> = Vec::new();
    let mut prev_was_lower = false;
    let mut off = 0;
    while off < src.len() {
        let Some((cp, cp_len)) = decode_at(&src, off) else { break };
        let c = cp_i32(cp);
        if seps.contains(&cp) {
            out.push(joint);
            prev_was_lower = false;
        } else if unicode::is_upper(c) != 0 {
            if prev_was_lower {
                out.push(joint);
            }
            let Some(e) = encode_cp(unicode::to_lower(c)) else { break };
            out.extend_from_slice(&e);
            prev_was_lower = false;
        } else {
            out.extend_from_slice(&src[off..off + cp_len]);
            prev_was_lower = unicode::is_lower(c) != 0;
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringtosnakecase (ring_StringToSnakeCase): space, - and tab become _, and a lower-to-upper step takes an
/// _ before the lowered letter; an empty string for no string.
pub fn string_to_snake_case(h: Option<&StzString>) -> Option<StzString> {
    joined_lower(h, [0x20, 0x2D, 0x09], b'_')
}

/// stzenginestringtokebabcase (ring_StringToKebabCase): space, _ and tab become -, as snakecase does with _.
pub fn string_to_kebab_case(h: Option<&StzString>) -> Option<StzString> {
    joined_lower(h, [0x20, 0x5F, 0x09], b'-')
}

/// The case `map` gives `cp` (utf8proc's toupper or tolower), the codepoint itself when it answers a negative value,
/// encoded; None when it cannot be encoded.
fn mapped(map: fn(i32) -> i32, cp: i32) -> Option<Vec<u8>> {
    let m = map(cp);
    encode_cp(if m >= 0 { m } else { cp })
}

/// stzenginestringtopascalcase (ring_StringToPascalCase): spaces, _ and - are dropped and start a word, and so does an
/// upper case codepoint after a codepoint that is not upper case; a word's first codepoint is raised and its others
/// lowered. A codepoint that cannot be encoded is dropped. The null handle for no string.
pub fn string_to_pascal_case(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return core::str_from(&[]);
    }
    let mut out: Vec<u8> = Vec::new();
    let mut capitalize_next = true;
    let mut prev_was_lower = false;
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = lead_fits(&src, off) else { break };
        let cp_val = decode_codepoint(&src, off, cp_len);
        if unicode::is_space(cp_val) != 0 || cp_val == 0x5F || cp_val == 0x2D {
            capitalize_next = true;
            prev_was_lower = false;
            off += cp_len;
            continue;
        }
        let is_upper = unicode::is_upper(cp_val) != 0;
        if prev_was_lower && is_upper {
            capitalize_next = true;
        }
        let map: fn(i32) -> i32 = if capitalize_next { unicode::to_upper } else { unicode::to_lower };
        let Some(e) = mapped(map, cp_val) else {
            off += cp_len;
            continue;
        };
        out.extend_from_slice(&e);
        capitalize_next = false;
        prev_was_lower = !is_upper;
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringcapitalizewords (ring_StringCapitalizeWords): the first codepoint after each space (and at the start)
/// raised, everything else as written; the null handle for no string.
pub fn string_capitalize_words(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return core::str_from(&[]);
    }
    let mut out: Vec<u8> = Vec::new();
    let mut capitalize_next = true;
    let mut off = 0;
    while off < src.len() {
        let Some(cp_len) = lead_fits(&src, off) else { break };
        let cp_val = decode_codepoint(&src, off, cp_len);
        if unicode::is_space(cp_val) != 0 {
            out.extend_from_slice(&src[off..off + cp_len]);
            capitalize_next = true;
        } else if capitalize_next {
            let Some(e) = mapped(unicode::to_upper, cp_val) else {
                off += cp_len;
                continue;
            };
            out.extend_from_slice(&e);
            capitalize_next = false;
        } else {
            out.extend_from_slice(&src[off..off + cp_len]);
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringtosentencecase (ring_StringToSentenceCase): the first ASCII letter raised, every later ASCII A to Z
/// lowered; a codepoint of several bytes before the first ASCII letter is kept and counts as the first letter.
pub fn string_to_sentence_case(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return core::str_from(&[]);
    }
    let mut out: Vec<u8> = Vec::new();
    let mut off = 0;
    let mut first_letter_done = false;
    while off < src.len() {
        let Some(cp_len) = lead_fits(&src, off) else { break };
        if cp_len == 1 {
            let c = src[off];
            if !first_letter_done && c.is_ascii_alphabetic() {
                out.push(crate::ascii::upper(c));
                first_letter_done = true;
                off += 1;
                continue;
            }
            if first_letter_done && c.is_ascii_uppercase() {
                out.push(c + 32);
                off += 1;
                continue;
            }
        }
        out.extend_from_slice(&src[off..off + cp_len]);
        if !first_letter_done && cp_len > 1 {
            first_letter_done = true;
        }
        off += cp_len;
    }
    Some(StzString::from_vec(out))
}

/// alternating and Spongebob case: the ASCII letters, BYTE by byte, lowered and raised in turn, the first one lowered
/// when `first_upper` is false; every other byte as it is.
fn alternate(src: &[u8], first_upper: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut letter_idx: usize = 0;
    for &c in src {
        if c.is_ascii_alphabetic() {
            let upper = (letter_idx % 2 == 0) == first_upper;
            out.push(if upper { crate::ascii::upper(c) } else { crate::ascii::lower(c) });
            letter_idx += 1;
        } else {
            out.push(c);
        }
    }
    out
}

/// stzenginestringtoalternatingcase (ring_StringToAlternatingCase): the ASCII letters lowered and raised in turn, the
/// first lowered ("hello world" gives "hElLo wOrLd"); the null handle for no string.
pub fn string_to_alternating_case(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return core::str_from(&[]);
    }
    Some(StzString::from_vec(alternate(&src, false)))
}

/// stzenginestringtospongebobcase (ring_StringToSpongebobCase): as alternatingcase, the first letter raised.
pub fn string_to_spongebob_case(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    Some(StzString::from_vec(alternate(&src, true)))
}

/// stzenginestringtotitlecasestrict (ring_StringToTitleCaseStrict): BYTE by byte, the first byte of each word raised
/// when it is a to z, the others lowered when A to Z; a word starts after a space, a tab or a line feed.
pub fn string_to_title_case_strict(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::with_capacity(src.len());
    let mut word_start = true;
    for &c in src.iter() {
        if c == b' ' || c == b'\t' || c == b'\n' {
            out.push(c);
            word_start = true;
        } else if word_start {
            out.push(if c.is_ascii_lowercase() { c - 32 } else { c });
            word_start = false;
        } else {
            out.push(if c.is_ascii_uppercase() { c + 32 } else { c });
        }
    }
    Some(StzString::from_vec(out))
}

/// dot and path case: BYTE by byte, an A to Z lowered with `sep` before it (but not first, nor right after a
/// separator); _, - and space become one `sep` (but not first).
fn separated_case(src: &[u8], sep: u8) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len());
    let mut prev_sep = false;
    for (idx, &c) in src.iter().enumerate() {
        if c.is_ascii_uppercase() {
            if idx > 0 && !prev_sep {
                out.push(sep);
            }
            out.push(c + 32);
            prev_sep = false;
        } else if c == b'_' || c == b'-' || c == b' ' {
            if !prev_sep && idx > 0 {
                out.push(sep);
            }
            prev_sep = true;
        } else {
            out.push(c);
            prev_sep = false;
        }
    }
    out
}

/// stzenginestringtodotcase (ring_StringToDotCase): helloWorld gives hello.world.
pub fn string_to_dot_case(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    Some(StzString::from_vec(separated_case(&src, b'.')))
}

/// stzenginestringtopathcase (ring_StringToPathCase): helloWorld gives hello/world.
pub fn string_to_path_case(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    Some(StzString::from_vec(separated_case(&src, b'/')))
}

/// stzenginestringtoconstantcase (ring_StringToConstantCase): BYTE by byte, a to z raised; space, - and tab become one
/// _ (but not first); an A to Z after an a to z takes an _ before it.
pub fn string_to_constant_case(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out: Vec<u8> = Vec::with_capacity(src.len());
    let mut prev_was_sep = false;
    for (idx, &c) in src.iter().enumerate() {
        if c == b' ' || c == b'-' || c == b'\t' {
            if !prev_was_sep && idx > 0 {
                out.push(b'_');
            }
            prev_was_sep = true;
        } else if c.is_ascii_lowercase() {
            out.push(c - 32);
            prev_was_sep = false;
        } else if c.is_ascii_uppercase() {
            if idx > 0 && !prev_was_sep && src[idx - 1].is_ascii_lowercase() {
                out.push(b'_');
            }
            out.push(c);
            prev_was_sep = false;
        } else {
            out.push(c);
            prev_was_sep = false;
        }
    }
    Some(StzString::from_vec(out))
}

/// dotlessMapCp: a codepoint's dotless form (Latin i and j to their dotless letters, accented vowels and c, n, y to
/// their base, the Arabic dotted letters to their rasm); every other codepoint itself. Noon is the caller's.
fn dotless_map_cp(cp: i32) -> i32 {
    match cp {
        0x69 | 0xEC | 0xED | 0xEE | 0xEF | 0x131 => 0x131,
        0x6A | 0x237 => 0x237,
        0xE0..=0xE5 => 0x61,
        0xE8..=0xEB => 0x65,
        0xF2..=0xF6 | 0xF8 => 0x6F,
        0xF9..=0xFC => 0x75,
        0xE7 => 0x63,
        0xF1 => 0x6E,
        0xFD | 0xFF => 0x79,
        0x64A => 0x66E,
        0x62E | 0x62C => 0x62D,
        0x630 => 0x62F,
        0x632 => 0x631,
        0x634 => 0x633,
        0x636 => 0x635,
        0x638 => 0x637,
        0x643 => 0x6A9,
        0x63A => 0x639,
        0x628 | 0x62A | 0x62B => 0x66E,
        0x642 | 0x641 => 0x66F,
        0x629 => 0x647,
        _ => cp,
    }
}

/// stzenginestringdotless (ring_StringDotless): a new string of the dotless skeleton, CODEPOINT by codepoint (lenient
/// walk); noon (U+0646) becomes the tooth U+066E before an Arabic letter (U+0621 to U+064A) and U+06BA otherwise. The
/// null handle for no string.
pub fn string_dotless(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let cp_len = len_or_1(bytes[i]);
        let cp_end = (i + cp_len).min(bytes.len());
        let cp = decode_codepoint(&bytes, i, cp_len);
        let out_cp = if cp == 0x646 {
            let mut fin = true;
            if cp_end < bytes.len() {
                let nlen = len_or_1(bytes[cp_end]);
                let ncp = decode_codepoint(&bytes, cp_end, nlen);
                if (0x621..=0x64A).contains(&ncp) {
                    fin = false;
                }
            }
            if fin { 0x6BA } else { 0x66E }
        } else {
            dotless_map_cp(cp)
        };
        match (out_cp != cp).then(|| encode_cp(out_cp)).flatten() {
            Some(e) => out.extend_from_slice(&e),
            None => out.extend_from_slice(&bytes[i..cp_end]),
        }
        i = cp_end;
    }
    Some(StzString::from_vec(out))
}

/// stzenginestringgroupinsert (ring_StringGroupInsert): a new string with `sep` inserted every `step` CODEPOINTS --
/// counted from the left when `backward` is 0, from the right otherwise (the first group may then be shorter). The
/// text as it is for a step of 0 or an empty sep; the null handle for no string.
pub fn string_group_insert(h: Option<&StzString>, sep: &[u8], step: usize, backward: i32) -> Option<StzString> {
    let s = h?;
    let bytes = s.slice();
    if bytes.is_empty() {
        return core::str_new();
    }
    if step < 1 {
        return Some(StzString::from_vec(bytes.to_vec()));
    }
    let total = core::utf8_codepoint_count(&bytes);
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i: usize = 0;
    let mut pos = 0;
    while pos < bytes.len() {
        let cp_len = len_or_1(bytes[pos]);
        let cp_end = (pos + cp_len).min(bytes.len());
        if i > 0 {
            // on a text that is not UTF-8, i can pass total: Zig's subtraction then stops the host, this one panics
            let do_ins = if backward != 0 { (total - i) % step == 0 } else { i % step == 0 };
            if do_ins && !sep.is_empty() {
                out.extend_from_slice(sep);
            }
        }
        out.extend_from_slice(&bytes[pos..cp_end]);
        pos = cp_end;
        i += 1;
    }
    Some(StzString::from_vec(out))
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
        assert_eq!(text(string_to_upper(Some(&s("hello")))), "HELLO");
        assert_eq!(text(string_to_lower(Some(&s("HELLO")))), "hello");
        assert_eq!(text(string_swap_case(Some(&s("Hello World")))), "hELLO wORLD");
        assert_eq!(text(string_to_camel_case(Some(&s("hello world")))), "helloWorld");
        assert_eq!(text(string_to_snake_case(Some(&s("helloWorld")))), "hello_world");
        assert_eq!(text(string_capitalize_first(Some(&s("hello")))), "Hello");
        assert_eq!(text(string_to_kebab_case(Some(&s("helloWorld")))), "hello-world");
        assert_eq!(text(string_to_pascal_case(Some(&s("hello world")))), "HelloWorld");
        assert_eq!(text(string_to_sentence_case(Some(&s("hELLO WORLD")))), "Hello world");
        assert_eq!(text(string_to_constant_case(Some(&s("helloWorld")))), "HELLO_WORLD");
    }

    /// The values of string_guard_e.haro, scenes E0 to E4, worked out by hand from the Zig: the port must give each.
    #[test]
    fn the_guard_values_worked_out_by_hand() {
        use crate::compare::*;
        use crate::inspect::*;
        let st = |t: &str| StzString::from_vec(t.as_bytes().to_vec());
        let b = |t: &str| t.as_bytes().to_vec();
        let d = |r: Option<StzString>| r.expect("a string").to_vec();
        let (e, ec, sz, three, beh, fatha, tatweel, acute, copy, alpha) =
            ("\u{e9}", "\u{c9}", "\u{df}", "\u{663}", "\u{628}", "\u{64e}", "\u{640}", "\u{301}", "\u{a9}", "\u{3b1}");
        // E0
        assert_eq!(d(string_to_upper(Some(&st("abc")))), b("ABC"));
        assert_eq!(d(string_dotless(Some(&st("i")))), b("\u{131}"));
        assert_eq!(d(string_group_insert(Some(&st("1234567")), b",", 3, 1)), b("1,234,567"));
        assert_eq!(d(string_to_title(Some(&st("hello world")))), b("Hello World"));
        assert_eq!(d(string_foldcase(Some(&st("ABC")))), b("abc"));
        assert_eq!(string_is_empty(Some(&st(""))), 1);
        assert_eq!(string_is_whitespace(Some(&st("  "))), 1);
        assert_eq!(string_is_only_type(Some(&st("123")), 1), 1);
        assert_eq!(d(string_swap_case(Some(&st("aB")))), b("Ab"));
        assert_eq!(string_contains_char(Some(&st("abc")), 98), 1);
        assert_eq!(string_is_title_case(Some(&st("Hello World"))), 1);
        assert_eq!(string_is_numeric_string(Some(&st("-42"))), 1);
        assert_eq!(string_is_hex_string(Some(&st("0xFF"))), 1);
        assert_eq!(string_is_binary_string(Some(&st("0b101"))), 1);
        assert_eq!(string_is_octal_string(Some(&st("0o17"))), 1);
        assert_eq!(string_prefix_count(Some(&st("ababx")), b"ab"), 2);
        assert_eq!(string_suffix_count(Some(&st("xabab")), b"ab"), 2);
        assert_eq!(d(string_common_suffix(Some(&st("running")), Some(&st("jumping")))), b("ing"));
        assert_eq!(string_is_chars_sorted_desc(Some(&st("cba"))), 1);
        assert_eq!(d(string_decapitalize_first(Some(&st("Hello")))), b("hello"));
        assert_eq!(string_contains_any_of(Some(&st("hello")), b"xo"), 1);
        assert_eq!(string_contains_all_of(Some(&st("hello")), b"ho"), 1);
        assert_eq!(string_is_punctuation2(Some(&st(".,!"))), 1);
        assert_eq!(string_is_mark(Some(&st(acute))), 1);
        assert_eq!(string_is_control(Some(&st("\t"))), 1);
        assert_eq!(string_has_symbol(Some(&st("a+b"))), 1);
        assert_eq!(string_has_mark(Some(&st(&format!("e{acute}")))), 1);
        assert_eq!(string_is_identifier(Some(&st("_a1"))), 1);
        assert_eq!(string_contains_only(Some(&st("abba")), b"ab"), 1);
        assert_eq!(d(string_capitalize_words(Some(&st("hello world")))), b("Hello World"));
        assert_eq!(string_is_balanced(Some(&st("(a[b]{c})"))), 1);
        assert_eq!(string_is_url_like(Some(&st("https://x.org"))), 1);
        assert_eq!(string_is_float(Some(&st("3.14"))), 1);
        assert_eq!(d(string_to_alternating_case(Some(&st("hello")))), b("hElLo"));
        assert_eq!(d(string_common_chars(Some(&st("hello")), Some(&st("world")))), b("lo"));
        assert_eq!(string_is_kebab_case(Some(&st("kebab-case"))), 1);
        assert_eq!(d(string_longest_common_prefix(Some(&st("interview")), Some(&st("internet")))), b("inter"));
        assert_eq!(d(string_longest_common_suffix(Some(&st("walking")), Some(&st("talking")))), b("alking"));
        assert_eq!(d(string_to_title_case_strict(Some(&st("hELLO wORLD")))), b("Hello World"));
        assert_eq!(string_is_palindrome_words(Some(&st("dog cat dog"))), 1);
        assert_eq!(d(string_to_spongebob_case(Some(&st("hello")))), b("HeLlO"));
        assert_eq!(d(string_to_dot_case(Some(&st("helloWorld")))), b("hello.world"));
        assert_eq!(d(string_to_path_case(Some(&st("helloWorld")))), b("hello/world"));
        assert_eq!(d(string_diff_chars(Some(&st("abc")), Some(&st("bcd")))), b("a"));
        assert_eq!(string_is_isogram(Some(&st("abc"))), 1);
        assert_eq!(string_contains_arabic(Some(&st(beh))), 1);
        assert_eq!(string_has_mixed_case(Some(&st("Ab"))), 1);
        assert_eq!(string_compare_cs(Some(&st("ABC")), Some(&st("abc")), 0), 0);
        assert_eq!(string_suffix_count_cs(Some(&st("xAbAb")), b"ab", 0), 2);
        assert_eq!(d(string_common_prefix_cs(Some(&st("HELLO there")), Some(&st("hello world")), 0)), b("HELLO "));
        assert_eq!(d(string_common_suffix_cs(Some(&st("RUNNING")), Some(&st("jumping")), 0)), b("ING"));
        assert_eq!(d(string_common_chars_cs(Some(&st("HELLO")), Some(&st("world")), 0)), b("LO"));
        assert_eq!(d(string_longest_common_prefix_cs(Some(&st("ab")), Some(&st("ac")), 1)), b("a"));
        assert_eq!(d(string_longest_common_suffix_cs(Some(&st("xb")), Some(&st("yb")), 1)), b("b"));
        assert_eq!(d(string_diff_chars_cs(Some(&st("ABC")), Some(&st("bcd")), 0)), b("A"));
        assert_eq!(string_contains_any_of_cs(Some(&st("HELLO")), b"xo", 0), 1);
        assert_eq!(string_contains_all_of_cs(Some(&st("HELLO")), b"ho", 0), 1);
        assert_eq!(string_contains_only_cs(Some(&st("ABBA")), b"ab", 0), 1);
        assert_eq!(string_is_anagram_cs(Some(&st("Listen")), Some(&st("Silent")), 0), 1);
        // E1
        assert_eq!(string_is_numeric(Some(&st(three))), 0);
        assert_eq!(string_is_digit(Some(&st(&format!("1{three}")))), 1);
        assert_eq!(string_is_palindrome(Some(&st(&format!("{e}a{e}")))), 1);
        assert_eq!(string_is_palindrome(Some(&st(&format!("ab{e}")))), 0);
        assert_eq!(string_is_uppercase(Some(&st("ABC 123"))), 1);
        assert_eq!(string_is_uppercase(Some(&st("123"))), 0);
        assert_eq!(string_is_lowercase(Some(&st(&format!("{e}t{e}")))), 1);
        assert_eq!(string_is_whitespace(Some(&st("\t\n "))), 1);
        assert_eq!(string_is_only_type(Some(&st("abc")), 42), 0);
        assert_eq!(string_is_only_type(Some(&st(&format!("{three}1"))), 9), 1);
        assert_eq!(string_is_title_case(Some(&st("Hello-World"))), 0);
        assert_eq!(string_contains_char(Some(&st(&format!("h{e}"))), 233), 1);
        assert_eq!(string_contains_char(Some(&st(&format!("h{e}"))), 195), 0);
        assert_eq!(string_is_word(Some(&st(&format!("{beh}{fatha}{tatweel}")))), 1);
        assert_eq!(string_is_numeric_string(Some(&st("+"))), 0);
        assert_eq!(string_is_numeric_string(Some(&st(&format!("-{three}2")))), 1);
        assert_eq!(string_is_hex_string(Some(&st("0x"))), 0);
        assert_eq!(string_is_hex_string(Some(&st("cafe"))), 1);
        assert_eq!(string_is_octal_string(Some(&st("0O78"))), 0);
        assert_eq!(string_is_chars_sorted_asc(Some(&st(&format!("aab{e}")))), 1);
        assert_eq!(string_contains_any_of(Some(&st("abc")), b""), 0);
        assert_eq!(string_contains_all_of(Some(&st("abc")), b""), 1);
        assert_eq!(string_contains_any_of_cs(Some(&st(&format!("caf{ec}"))), e.as_bytes(), 0), 1);
        assert_eq!(string_contains_any_of_cs(Some(&st(&format!("caf{ec}"))), e.as_bytes(), 1), 0);
        assert_eq!(string_contains_only(Some(&st("")), b""), 1);
        assert_eq!(string_contains_only(Some(&st("a")), b""), 0);
        assert_eq!(string_contains_only_cs(Some(&st("AbA")), b"ab", 0), 1);
        assert_eq!(string_contains_only(Some(&st(&format!("{e}a"))), format!("a{e}").as_bytes()), 1);
        assert_eq!(string_is_identifier(Some(&st(&format!("{e}t{e}_2")))), 1);
        assert_eq!(string_is_anagram(Some(&st("")), Some(&st(""))), 1);
        assert_eq!(string_is_anagram(Some(&st("Listen")), Some(&st("Silent"))), 0);
        assert_eq!(string_is_pangram(Some(&st("abcdefghijklmnopqrstuvwxy"))), 0);
        assert_eq!(string_is_pangram(Some(&st("ABCDEFGHIJKLMNOPQRSTUVWXYZ"))), 1);
        for (t, want) in [("(]", 0), (")(", 0), ("((", 0), ("", 1)] {
            assert_eq!(string_is_balanced(Some(&st(t))), want, "{t}");
        }
        for (t, want) in [("a@b.c", 1), ("a@@b.c", 0), ("@ab.c", 0), ("ab@.c", 0), ("ab@c.", 0), ("ab@cd", 0)] {
            assert_eq!(string_is_email_like(Some(&st(t))), want, "{t}");
        }
        for (t, want) in [("http://a", 1), ("ftp://a", 0), ("HTTP://a", 0)] {
            assert_eq!(string_is_url_like(Some(&st(t))), want, "{t}");
        }
        for (t, want) in [(".5", 1), ("5.", 1), (".", 0), ("1.2.3", 0), ("-0.5", 1), ("12", 0)] {
            assert_eq!(string_is_float(Some(&st(t))), want, "{t}");
        }
        for (t, want) in [("Camel", 0), ("camel", 0), ("camel_Case", 0)] {
            assert_eq!(string_is_camel_case(Some(&st(t))), want, "{t}");
        }
        for (t, want) in [("a1_b2", 1), ("snake__case", 0), ("snake_", 0), ("snake", 0), ("Snake_case", 0)] {
            assert_eq!(string_is_snake_case(Some(&st(t))), want, "{t}");
        }
        assert_eq!(string_is_kebab_case(Some(&st("a-b-c"))), 1);
        assert_eq!(string_is_kebab_case(Some(&st("a--b"))), 0);
        for (t, want) in [("a b a", 1), ("a b c", 0), ("  dog   cat  dog ", 1), ("", 1)] {
            assert_eq!(string_is_palindrome_words(Some(&st(t))), want, "{t}");
        }
        assert_eq!(string_is_isogram(Some(&st("Alpha"))), 0);
        assert_eq!(string_is_isogram(Some(&st("abc-d"))), 1);
        assert_eq!(string_contains_latin(Some(&st(e))), 1);
        assert_eq!(string_contains_latin(Some(&st(beh))), 0);
        assert_eq!(string_contains_latin(Some(&st(alpha))), 0);
        assert_eq!(string_has_mixed_case(Some(&st(&format!("{e}A")))), 1);
        assert_eq!(string_is_symbol(Some(&st(copy))), 1);
        assert_eq!(string_is_mark(Some(&st(&format!("e{acute}")))), 0);
        assert_eq!(string_is_control(Some(&st("\ta"))), 0);
        // E2
        assert_eq!(string_compare(Some(&st("ab")), Some(&st("abc"))), -1);
        assert_eq!(string_compare(Some(&st("")), Some(&st(""))), 0);
        assert_eq!(string_compare(Some(&st("z")), Some(&st(e))), -1);
        assert_eq!(string_compare(Some(&st(e)), Some(&st("f"))), 1);
        assert_eq!(string_compare_cs(Some(&st("ABC")), Some(&st("abd")), 0), -1);
        assert_eq!(string_compare_cs(Some(&st("ABC")), Some(&st("abc")), 1), -1);
        assert_eq!(string_compare_cs(Some(&st("STRASSE")), Some(&st(&format!("stra{sz}e"))), 0), 0);
        assert_eq!(string_prefix_count(Some(&st("abababx")), b"ab"), 3);
        assert_eq!(string_prefix_count(Some(&st("ab")), b"ab"), 1);
        assert_eq!(string_prefix_count(Some(&st("aaa")), b"aa"), 1);
        assert_eq!(string_suffix_count(Some(&st(&format!("{e}{e}"))), e.as_bytes()), 2);
        assert_eq!(string_prefix_count_cs(Some(&st("ABABx")), b"ab", 0), 2);
        assert_eq!(string_suffix_count_cs(Some(&st("xABab")), b"Ab", 0), 2);
        assert_eq!(d(string_common_prefix(Some(&st(&format!("h{e}llo"))), Some(&st(&format!("h{e}lp"))))), b(&format!("h{e}l")));
        assert_eq!(d(string_common_prefix(Some(&st(e)), Some(&st(ec)))), b(""));
        assert_eq!(d(string_longest_common_prefix(Some(&st(e)), Some(&st(ec)))), vec![195]);
        assert_eq!(d(string_common_suffix(Some(&st(&format!("caf{e}"))), Some(&st(&format!("th{e}"))))), b(e));
        assert_eq!(d(string_common_suffix(Some(&st(e)), Some(&st(copy)))), b(""));
        assert_eq!(d(string_longest_common_suffix(Some(&st(e)), Some(&st(copy)))), vec![169]);
        assert_eq!(d(string_common_suffix(Some(&st("")), Some(&st("a")))), b(""));
        assert_eq!(d(string_common_prefix_cs(Some(&st(&format!("Stra{sz}e"))), Some(&st("STRASSE")), 0)), b(&format!("Stra{sz}e")));
        assert_eq!(d(string_common_suffix_cs(Some(&st("WALKING")), Some(&st("talking")), 0)), b("ALKING"));
        assert_eq!(d(string_common_chars(Some(&st(&format!("a{e}b"))), Some(&st(&format!("{e}ba"))))), b("ab"));
        assert_eq!(d(string_common_chars_cs(Some(&st(&format!("a{e}b"))), Some(&st(&format!("{ec}B"))), 0)), b(&format!("{e}b")));
        assert_eq!(d(string_common_chars(Some(&st("aab")), Some(&st("ba")))), b("ab"));
        assert_eq!(d(string_diff_chars(Some(&st("hello")), Some(&st("world")))), b("he"));
        assert_eq!(d(string_diff_chars(Some(&st(&format!("{e}a"))), Some(&st(ec)))), vec![169, b'a']);
        assert_eq!(d(string_diff_chars_cs(Some(&st(&format!("{e}a"))), Some(&st(ec)), 0)), b("a"));
        assert_eq!(string_commonality(Some(&st("aabbc")), Some(&st("cab"))), 3);
        assert_eq!(string_commonality(Some(&st(e)), Some(&st(ec))), 1);
        assert_eq!(string_commonality_cs(Some(&st(e)), Some(&st(ec)), 0), 1);
        assert_eq!(string_hamming_weight(Some(&st(e))), 8);
        assert_eq!(d(string_longest_common_prefix_cs(Some(&st("ABc")), Some(&st("abd")), 0)), b("AB"));
        assert_eq!(d(string_longest_common_suffix_cs(Some(&st("xBC")), Some(&st("ybc")), 0)), b("BC"));
        assert_eq!(d(string_longest_common_suffix(Some(&st("ab")), Some(&st("")))), b(""));
        // E3
        assert_eq!(d(string_to_upper(Some(&st(&format!("h{e}llo"))))), b(&format!("H{ec}LLO")));
        assert_eq!(d(string_to_upper(Some(&st(&format!("stra{sz}e"))))), b("STRASSE"));
        assert_eq!(d(string_to_lower(Some(&st(&format!("ABC{ec}"))))), b(&format!("abc{e}")));
        assert_eq!(d(string_to_lower(Some(&st("\u{130}")))), b("i\u{307}"));
        assert_eq!(d(string_to_title(Some(&st("hELLO wORLD")))), b("Hello World"));
        assert_eq!(d(string_to_title(Some(&st("x1y z")))), b("X1y Z"));
        assert_eq!(d(string_foldcase(Some(&st(&format!("Stra{sz}e"))))), b("strasse"));
        assert_eq!(d(string_swap_case(Some(&st(&format!("h{e}LLO"))))), b(&format!("H{ec}llo")));
        assert_eq!(d(string_swap_case(Some(&st("a1 B")))), b("A1 b"));
        assert_eq!(d(string_swap_case(Some(&st(sz)))), b("SS"));
        assert_eq!(d(string_capitalize_first(Some(&st(&format!("{e}t{e}"))))), b(&format!("{e}t{e}")));
        assert_eq!(d(string_capitalize_first(Some(&st("")))), b(""));
        assert_eq!(d(string_decapitalize_first(Some(&st("ABC")))), b("aBC"));
        assert_eq!(d(string_to_camel_case(Some(&st("Hello World")))), b("helloWorld"));
        assert_eq!(d(string_to_camel_case(Some(&st("my_var-name")))), b("myVarName"));
        assert_eq!(d(string_to_camel_case(Some(&st("ABC")))), b("aBC"));
        assert_eq!(d(string_to_snake_case(Some(&st("Hello World")))), b("hello_world"));
        assert_eq!(d(string_to_snake_case(Some(&st("HTTPServer")))), b("httpserver"));
        assert_eq!(d(string_to_snake_case(Some(&st("a-b c")))), b("a_b_c"));
        assert_eq!(d(string_to_kebab_case(Some(&st("my_var Name")))), b("my-var-name"));
        assert_eq!(d(string_to_pascal_case(Some(&st("hello_world-foo bar")))), b("HelloWorldFooBar"));
        assert_eq!(d(string_to_pascal_case(Some(&st("helloWorld")))), b("HelloWorld"));
        assert_eq!(d(string_to_pascal_case(Some(&st("HELLO")))), b("Hello"));
        assert_eq!(d(string_to_pascal_case(Some(&st("")))), b(""));
        assert_eq!(d(string_capitalize_words(Some(&st("hello  wORLD")))), b("Hello  WORLD"));
        assert_eq!(d(string_capitalize_words(Some(&st(&format!("{e}t{e} x"))))), b(&format!("{ec}t{e} X")));
        assert_eq!(d(string_to_sentence_case(Some(&st("123 abc DEF")))), b("123 Abc def"));
        assert_eq!(d(string_to_sentence_case(Some(&st(&format!("{e}COLE"))))), b(&format!("{e}cole")));
        assert_eq!(d(string_to_alternating_case(Some(&st("hello world")))), b("hElLo WoRlD"));
        assert_eq!(d(string_to_spongebob_case(Some(&st("hello world")))), b("HeLlO wOrLd"));
        assert_eq!(d(string_to_title_case_strict(Some(&st("the CAT\nsat")))), b("The Cat\nSat"));
        assert_eq!(d(string_to_title_case_strict(Some(&st("x-ray y")))), b("X-ray Y"));
        assert_eq!(d(string_to_dot_case(Some(&st("HelloWorld")))), b("hello.world"));
        assert_eq!(d(string_to_dot_case(Some(&st("a__b")))), b("a.b"));
        assert_eq!(d(string_to_path_case(Some(&st("my-file name")))), b("my/file/name"));
        assert_eq!(d(string_to_constant_case(Some(&st("hello world-x")))), b("HELLO_WORLD_X"));
        assert_eq!(d(string_to_constant_case(Some(&st("HTTPServer")))), b("HTTPSERVER"));
        assert_eq!(d(string_to_constant_case(Some(&st("  a")))), b("A"));
        assert_eq!(d(string_dotless(Some(&st(&format!("ij{e}"))))), vec![196, 177, 200, 183, b'e']);
        assert_eq!(d(string_dotless(Some(&st("\u{646}\u{628}")))), vec![217, 174, 217, 174]);
        assert_eq!(d(string_dotless(Some(&st("\u{646}")))), vec![218, 186]);
        assert_eq!(d(string_dotless(Some(&st("\u{646} ")))), vec![218, 186, b' ']);
        assert_eq!(d(string_group_insert(Some(&st("1234567")), b",", 3, 0)), b("123,456,7"));
        assert_eq!(d(string_group_insert(Some(&st("123456")), b" ", 3, 1)), b("123 456"));
        assert_eq!(d(string_group_insert(Some(&st("abc")), b",", 0, 0)), b("abc"));
        assert_eq!(d(string_group_insert(Some(&st("abc")), b"", 1, 0)), b("abc"));
        assert_eq!(d(string_group_insert(Some(&st(&e.repeat(4))), b"-", 2, 0)), b(&format!("{e}{e}-{e}{e}")));
        assert_eq!(d(string_group_insert(Some(&st("ab")), b"--", 1, 0)), b("a--b"));
        // E4: the null handle
        for f in [string_to_upper, string_to_lower, string_to_title, string_foldcase, string_to_camel_case, string_to_snake_case, string_to_kebab_case] {
            assert_eq!(d(f(None)), b(""));
        }
        for f in [
            string_swap_case,
            string_dotless,
            string_capitalize_first,
            string_decapitalize_first,
            string_to_pascal_case,
            string_capitalize_words,
            string_to_sentence_case,
            string_to_alternating_case,
            string_to_title_case_strict,
            string_to_spongebob_case,
            string_to_dot_case,
            string_to_path_case,
            string_to_constant_case,
        ] {
            assert!(f(None).is_none());
        }
        assert!(string_group_insert(None, b",", 3, 0).is_none());
        assert!(string_common_prefix(None, Some(&st("a"))).is_none());
        assert!(string_longest_common_suffix_cs(Some(&st("a")), None, 1).is_none());
        assert_eq!(string_compare(None, Some(&st("a"))), -2);
        assert_eq!(string_compare_cs(None, None, 0), -2);
        assert_eq!(string_is_empty(None), 1);
        assert_eq!(string_is_ascii(None), 1);
        assert_eq!(string_is_blank(None), 1);
        assert_eq!(string_contains_only(None, b"a"), 1);
        assert_eq!(string_is_balanced(None), 1);
        assert_eq!(string_contains_all_of(None, b""), 0);
        assert_eq!(string_is_palindrome_words(None), 0);
        assert_eq!(string_is_isogram(None), 0);
    }

    /// The two children of scene E5 whose Zig stops the host: the port panics, which the seam refuses.
    #[test]
    fn the_host_stops_of_zig_panic_here() {
        use std::panic::{AssertUnwindSafe, catch_unwind};
        let cut = StzString::from_vec(vec![0xE2, b'a', b'b']);
        assert!(catch_unwind(AssertUnwindSafe(|| crate::inspect::string_is_palindrome(Some(&cut)))).is_err());
        let conts = StzString::from_vec(vec![0x80, 0x80]);
        assert!(catch_unwind(AssertUnwindSafe(|| string_group_insert(Some(&conts), b",", 1, 1))).is_err());
    }

    #[test]
    fn unicode_cases_dotless_and_groups() {
        assert_eq!(text(string_to_upper(Some(&s("straße")))), "STRASSE");
        assert_eq!(text(string_foldcase(Some(&s("Straße")))), "strasse");
        assert_eq!(text(string_dotless(Some(&s("\u{646}\u{628}")))), "\u{66E}\u{66E}");
        assert_eq!(text(string_dotless(Some(&s("\u{646}")))), "\u{6BA}");
        assert_eq!(text(string_group_insert(Some(&s("1234567")), b",", 3, 1)), "1,234,567");
        assert_eq!(text(string_group_insert(Some(&s("1234567")), b",", 3, 0)), "123,456,7");
        assert_eq!(text(string_to_camel_case(Some(&s(" ab")))), "aB");
        assert!(string_swap_case(None).is_none());
        assert_eq!(text(string_to_upper(None)), "");
    }
}
