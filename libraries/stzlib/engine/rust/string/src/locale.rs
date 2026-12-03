//! Part F of STRING-SPLIT-01: the locale functions of the string group, ported from `engine/src/string/locale.zig` and
//! their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for function.
//!
//! What they answer, as locale.zig numbers it: `detect_script` 0 unknown, 1 Latin, 2 Arabic, 3 Hebrew, 4 Cyrillic,
//! 5 Greek, 6 CJK, 7 Devanagari, 8 Thai, 99 mixed (two of the eight); `detect_direction` 0 LTR, 1 RTL, 2 mixed,
//! 3 neutral, voted by the strong bidi classes only (L against R and AL); `has_rtl` 1 for a codepoint of class R, AL
//! or AN; `script_names` the distinct names of pcre2's Unicode script table (lowercase, "common" for digits and
//! punctuation, "inherited" for combining marks) in the order they first appear, `script_count_all` their number and
//! `script_count` the number without common, inherited and unknown; `locale_compare` -1, 0 or 1 on the case folds
//! (the bytes when either text has none). The walks stop at the first byte that starts no valid sequence.
//!
//! pcre2's script table is read where Zig reads it: the two-stage tables `_pcre2_ucd_stage1_8`, `_pcre2_ucd_stage2_8`
//! and the records `_pcre2_ucd_records_8` of the pcre2 build.rs links (10.47), through C statics.
//!
//! Difference from the Zig column: `script_names` remembers every name (Zig remembers the first 64, so a later repeat
//! of a name past them is answered again).

use std::collections::HashSet;

use crate::core::StzString;
use crate::unicode;

const SCRIPT_UNKNOWN: i32 = 0;
const SCRIPT_LATIN: i32 = 1;
const SCRIPT_ARABIC: i32 = 2;
const SCRIPT_HEBREW: i32 = 3;
const SCRIPT_CYRILLIC: i32 = 4;
const SCRIPT_GREEK: i32 = 5;
const SCRIPT_CJK: i32 = 6;
const SCRIPT_DEVANAGARI: i32 = 7;
const SCRIPT_THAI: i32 = 8;
const SCRIPT_MIXED: i32 = 99;

const DIR_LTR: i32 = 0;
const DIR_RTL: i32 = 1;
const DIR_MIXED: i32 = 2;
const DIR_NEUTRAL: i32 = 3;

/// utf8proc's bidi classes this file judges: L, R and AL are strong; AN counts only for has_rtl.
const BIDI_L: i32 = 1;
const BIDI_R: i32 = 4;
const BIDI_AL: i32 = 5;
const BIDI_AN: i32 = 12;

/// The codepoints of a text, decoded by utf8proc, stopping at the first byte that starts no valid sequence.
fn codepoints(data: &[u8]) -> Vec<i32> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let cp = unicode::iterate(data, i);
        if cp < 0 {
            break;
        }
        let Ok(blen) = usize::try_from(unicode::cp_byte_len(data, i)) else { break };
        if blen == 0 {
            break;
        }
        i += blen;
        v.push(cp);
    }
    v
}

fn classify(cp: i32) -> i32 {
    if unicode::is_latin(cp) == 1 {
        SCRIPT_LATIN
    } else if unicode::is_arabic(cp) == 1 {
        SCRIPT_ARABIC
    } else if unicode::is_hebrew(cp) == 1 {
        SCRIPT_HEBREW
    } else if unicode::is_cyrillic(cp) == 1 {
        SCRIPT_CYRILLIC
    } else if unicode::is_greek(cp) == 1 {
        SCRIPT_GREEK
    } else if unicode::is_cjk(cp) == 1 {
        SCRIPT_CJK
    } else if unicode::is_devanagari(cp) == 1 {
        SCRIPT_DEVANAGARI
    } else if unicode::is_thai(cp) == 1 {
        SCRIPT_THAI
    } else {
        SCRIPT_UNKNOWN
    }
}

/// The one script of the eight the text's codepoints belong to; 99 for two of them, 0 for none.
pub fn string_detect_script(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return SCRIPT_UNKNOWN };
    let mut dominant = SCRIPT_UNKNOWN;
    for cp in codepoints(&s.slice()) {
        let script = classify(cp);
        if script == SCRIPT_UNKNOWN {
            continue;
        }
        if dominant == SCRIPT_UNKNOWN {
            dominant = script;
        } else if dominant != script {
            return SCRIPT_MIXED;
        }
    }
    dominant
}

fn own(t: &[u8]) -> Option<StzString> {
    Some(StzString::from_vec(t.to_vec()))
}

/// detect_script's name: Latin, Arabic, Hebrew, Cyrillic, Greek, CJK, Devanagari, Thai, Mixed or Unknown.
pub fn string_script_name(h: Option<&StzString>) -> Option<StzString> {
    let name: &[u8] = match string_detect_script(h) {
        SCRIPT_LATIN => b"Latin",
        SCRIPT_ARABIC => b"Arabic",
        SCRIPT_HEBREW => b"Hebrew",
        SCRIPT_CYRILLIC => b"Cyrillic",
        SCRIPT_GREEK => b"Greek",
        SCRIPT_CJK => b"CJK",
        SCRIPT_DEVANAGARI => b"Devanagari",
        SCRIPT_THAI => b"Thai",
        SCRIPT_MIXED => b"Mixed",
        _ => b"Unknown",
    };
    own(name)
}

/// The direction the strong bidi classes vote: RTL for R or AL, LTR for L, mixed for both, neutral for none.
pub fn string_detect_direction(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return DIR_NEUTRAL };
    let mut has_ltr = false;
    let mut has_rtl = false;
    for cp in codepoints(&s.slice()) {
        match unicode::bidi_class(cp) {
            BIDI_L => has_ltr = true,
            BIDI_R | BIDI_AL => has_rtl = true,
            _ => {}
        }
        if has_ltr && has_rtl {
            return DIR_MIXED;
        }
    }
    if has_rtl {
        DIR_RTL
    } else if has_ltr {
        DIR_LTR
    } else {
        DIR_NEUTRAL
    }
}

/// detect_direction's name: LTR, RTL, Mixed or Neutral.
pub fn string_direction_name(h: Option<&StzString>) -> Option<StzString> {
    let name: &[u8] = match string_detect_direction(h) {
        DIR_LTR => b"LTR",
        DIR_RTL => b"RTL",
        DIR_MIXED => b"Mixed",
        _ => b"Neutral",
    };
    own(name)
}

/// 1 when a codepoint has the bidi class R, AL or AN.
pub fn string_has_rtl(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    i32::from(codepoints(&s.slice()).into_iter().any(|cp| matches!(unicode::bidi_class(cp), BIDI_R | BIDI_AL | BIDI_AN)))
}

// ---- pcre2's script table ----------------------------------------------------------------------------------------------

/// pcre2's `ucd_record` (pcre2_internal.h, 10.47): the layout is pcre2's, and only `script` is read.
#[repr(C)]
#[allow(dead_code)]
struct UcdRecord {
    script: u8,
    chartype: u8,
    gbprop: u8,
    caseset: u8,
    other_case: i32,
    scriptx_bidiclass: u16,
    bprops: u16,
}

unsafe extern "C" {
    #[link_name = "_pcre2_ucd_records_8"]
    static UCD_RECORDS: [UcdRecord; 0];
    #[link_name = "_pcre2_ucd_stage1_8"]
    static UCD_STAGE1: [u16; 0];
    #[link_name = "_pcre2_ucd_stage2_8"]
    static UCD_STAGE2: [u16; 0];
}

const UCD_BLOCK_SIZE: u32 = 128;
const UCP_UNKNOWN: u8 = 98;
const UCP_COMMON: u8 = 99;
const UCP_INHERITED: u8 = 106;

/// pcre2's script code of a codepoint (its REAL_GET_UCD); 98, unknown, past U+10FFFF.
fn ucd_script_code(cp: u32) -> u8 {
    if cp > 0x10FFFF {
        return UCP_UNKNOWN;
    }
    let block = usize::try_from(cp / UCD_BLOCK_SIZE).expect("a block index");
    let within = usize::try_from(cp % UCD_BLOCK_SIZE).expect("an offset in a block");
    let size = usize::try_from(UCD_BLOCK_SIZE).expect("128");
    // SAFETY: pcre2's stage 1 holds one entry per 128-codepoint block up to U+10FFFF, stage 2 one per codepoint of
    // each block it names, and every record index of stage 2 is inside the records table (pcre2_ucd.c, generated
    // together); the three are read only.
    unsafe {
        let s1 = *(&raw const UCD_STAGE1).cast::<u16>().add(block);
        let idx = *(&raw const UCD_STAGE2).cast::<u16>().add(usize::from(s1) * size + within);
        (*(&raw const UCD_RECORDS).cast::<UcdRecord>().add(usize::from(idx))).script
    }
}

/// pcre2's script names by code, lowercase, as Ring's _aUnicodeScriptsXT names them (locale.zig's table).
const UCP_SCRIPT_NAMES: [&[u8]; 172] = [
    b"latin", b"greek", b"cyrillic", b"armenian", b"hebrew", b"arabic", b"syriac", b"thaana", b"devanagari",
    b"bengali", b"gurmukhi", b"gujarati", b"oriya", b"tamil", b"telugu", b"kannada", b"malayalam", b"sinhala",
    b"thai", b"tibetan", b"myanmar", b"georgian", b"hangul", b"ethiopic", b"cherokee", b"runic", b"mongolian",
    b"hiragana", b"katakana", b"bopomofo", b"han", b"yi", b"gothic", b"tagalog", b"hanunoo", b"buhid", b"tagbanwa",
    b"limbu", b"taile", b"linearb", b"shavian", b"cypriot", b"buginese", b"coptic", b"glagolitic", b"tifinagh",
    b"sylotinagri", b"phagspa", b"nko", b"kayahli", b"lycian", b"carian", b"lydian", b"avestan", b"samaritan",
    b"lisu", b"javanese", b"oldturkic", b"kaithi", b"mandaic", b"chakma", b"meroitichieroglyphs", b"sharada",
    b"takri", b"caucasianalbanian", b"duployan", b"elbasan", b"grantha", b"khojki", b"lineara", b"mahajani",
    b"manichaean", b"modi", b"oldpermic", b"psalterpahlavi", b"khudawadi", b"tirhuta", b"multani", b"oldhungarian",
    b"adlam", b"osage", b"tangut", b"masaramgondi", b"dogra", b"gunjalagondi", b"hanifirohingya", b"sogdian",
    b"nandinagari", b"yezidi", b"cyprominoan", b"olduyghur", b"toto", b"garay", b"gurungkhema", b"olonal", b"sunuwar",
    b"todhri", b"tulutigalari", b"unknown", b"common", b"lao", b"canadianaboriginal", b"ogham", b"khmer",
    b"olditalic", b"deseret", b"inherited", b"ugaritic", b"osmanya", b"braille", b"newtailue", b"oldpersian",
    b"kharoshthi", b"balinese", b"cuneiform", b"phoenician", b"sundanese", b"lepcha", b"olchiki", b"vai",
    b"saurashtra", b"rejang", b"cham", b"taitham", b"taiviet", b"egyptianhieroglyphs", b"bamum", b"meeteimayek",
    b"imperialaramaic", b"oldsoutharabian", b"inscriptionalparthian", b"inscriptionalpahlavi", b"batak", b"brahmi",
    b"meroiticcursive", b"miao", b"sorasompeng", b"bassavah", b"pahawhhmong", b"mendekikakui", b"mro",
    b"oldnortharabian", b"nabataean", b"palmyrene", b"paucinhau", b"siddham", b"warangciti", b"ahom",
    b"anatolianhieroglyphs", b"hatran", b"signwriting", b"bhaiksuki", b"marchen", b"newa", b"nushu", b"soyombo",
    b"zanabazarsquare", b"makasar", b"medefaidrin", b"oldsogdian", b"elymaic", b"nyiakengpuachuehmong", b"wancho",
    b"chorasmian", b"divesakuru", b"khitansmallscript", b"tangsa", b"vithkuqi", b"kawi", b"nagmundari", b"kiratrai",
    b"scriptcount",
];

fn script_code_of(cp: i32) -> u8 {
    ucd_script_code(u32::try_from(cp).expect("a decoded codepoint is not negative"))
}

fn script_name_of(code: u8) -> &'static [u8] {
    UCP_SCRIPT_NAMES.get(usize::from(code)).copied().unwrap_or(b"unknown")
}

/// `str_script_names`, which the list native stzenginestringscriptnameslist calls (its items joined by NUL bytes, as the Zig answers them)
pub fn str_script_names(h: Option<&StzString>) -> Option<StzString> {
    let Some(s) = h else { return own(b"") };
    let mut seen: HashSet<&[u8]> = HashSet::new();
    let mut out = Vec::new();
    for cp in codepoints(&s.slice()) {
        let name = script_name_of(script_code_of(cp));
        if seen.insert(name) {
            out.extend_from_slice(name);
            out.push(0);
        }
    }
    Some(StzString::from_vec(out))
}

fn script_count(h: Option<&StzString>, count_nonscripts: bool) -> i32 {
    let Some(s) = h else { return 0 };
    let codes: HashSet<u8> = codepoints(&s.slice())
        .into_iter()
        .map(script_code_of)
        .filter(|&c| count_nonscripts || !matches!(c, UCP_UNKNOWN | UCP_COMMON | UCP_INHERITED))
        .collect();
    i32::try_from(codes.len()).expect("at most 256 codes")
}

/// The number of distinct scripts, common, inherited and unknown included.
pub fn string_script_count_all(h: Option<&StzString>) -> i32 {
    script_count(h, true)
}

/// The number of distinct writing systems: common, inherited and unknown left out.
pub fn string_script_count(h: Option<&StzString>) -> i32 {
    script_count(h, false)
}

/// -1, 0 or 1 as the first text's case fold sorts before, with or after the second's (as bytes when either has
/// none); no string sorts first.
pub fn string_locale_compare(h1: Option<&StzString>, h2: Option<&StzString>) -> i32 {
    let (s1, s2) = match (h1, h2) {
        (None, None) => return 0,
        (None, Some(_)) => return -1,
        (Some(_), None) => return 1,
        (Some(a), Some(b)) => (a, b),
    };
    let d1 = s1.slice();
    let d2 = s2.slice();
    let order = match (unicode::casefold(&d1), unicode::casefold(&d2)) {
        (Some(f1), Some(f2)) => f1.cmp(&f2),
        _ => d1[..].cmp(&d2[..]),
    };
    match order {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    // the cases of locale.zig's own tests
    #[test]
    fn locale_zig_cases() {
        let marhaba = "\u{645}\u{631}\u{62d}\u{628}\u{627}";
        let shalom = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
        assert_eq!(string_detect_script(Some(&s("Hello World"))), SCRIPT_LATIN);
        assert_eq!(string_detect_script(Some(&s(marhaba))), SCRIPT_ARABIC);
        assert_eq!(string_detect_script(Some(&s(shalom))), SCRIPT_HEBREW);
        assert_eq!(string_detect_script(Some(&s("\u{4e16}\u{754c}"))), SCRIPT_CJK);
        assert_eq!(string_detect_script(Some(&s(&format!("Hello {marhaba}")))), SCRIPT_MIXED);
        assert_eq!(string_detect_direction(Some(&s("Hello"))), DIR_LTR);
        assert_eq!(string_detect_direction(Some(&s(marhaba))), DIR_RTL);
        assert_eq!(string_detect_direction(Some(&s(&format!("Hello {marhaba}")))), DIR_MIXED);
        assert_eq!(string_detect_direction(Some(&s(shalom))), DIR_RTL);
        assert_eq!(string_detect_direction(Some(&s(&format!("Hello {shalom}")))), DIR_MIXED);
        assert_eq!(string_has_rtl(Some(&s("\u{5e9}"))), 1);
        assert_eq!(string_detect_direction(Some(&s(","))), DIR_NEUTRAL);
        assert_eq!(string_detect_direction(Some(&s("\u{5b0}"))), DIR_NEUTRAL);
        assert_eq!(string_detect_direction(Some(&s("12345"))), DIR_NEUTRAL);
        assert_eq!(string_detect_direction(Some(&s("\u{663}"))), DIR_NEUTRAL);
        assert_eq!(string_has_rtl(Some(&s("\u{645}"))), 1);
        assert_eq!(string_has_rtl(Some(&s("abc"))), 0);
        assert_eq!(string_script_count(Some(&s("Hello"))), 1);
        assert_eq!(string_script_count(Some(&s(&format!("Hello {marhaba}")))), 2);
        assert_eq!(string_locale_compare(Some(&s("Hello")), Some(&s("hello"))), 0);
        assert_eq!(string_locale_compare(Some(&s("apple")), Some(&s("banana"))), -1);
        assert_eq!(string_script_name(Some(&s("Hello"))).unwrap().to_vec(), b"Latin");
        assert_eq!(string_direction_name(Some(&s(marhaba))).unwrap().to_vec(), b"RTL");
    }

    #[test]
    fn script_names_from_pcre2() {
        let r = str_script_names(Some(&s("a1\u{3b1}b\u{5d0}\u{301}"))).unwrap().to_vec();
        assert_eq!(r, b"latin\0common\0greek\0hebrew\0inherited\0");
        assert_eq!(string_script_count_all(Some(&s("a1\u{3b1}"))), 3);
        assert_eq!(string_script_count(Some(&s("a1\u{3b1}"))), 2);
        assert_eq!(str_script_names(None).unwrap().to_vec(), b"");
    }
}
