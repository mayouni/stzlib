//! Scripts: the code-point classes the layout reads (right to left, digits, combining marks, scripts written without
//! spaces), Arabic presentation forms back to their logical letters, the Arabic, Persian and Urdu letters a font
//! shares, the Greek mu, and the digits of other scripts -- ported from pdf.zig lines 2265-3270 at stzlib 9f08c4dec
//! (isRtlCp .. persianDigits), function for function.
//!
//! PFORMS_NFKC, the Unicode NFKC table of the Arabic presentation forms, was converted from the Zig's table
//! mechanically (731 entries, the same order: pform_of searches it by halves).

// the comparisons are kept as the Zig writes them, bound by bound
#![allow(clippy::manual_range_contains)]

use super::model::Block;
use super::num;

pub fn is_rtl_cp(cp: u32) -> bool {
    if is_arabic_digit(cp) {
        return false;
    }
    (cp >= 0x0590 && cp <= 0x08FF) || (cp >= 0xFB1D && cp <= 0xFDFF) || (cp >= 0xFE70 && cp <= 0xFEFF)
}

// Arabic-Indic and Extended (Persian) digits and their separators: a number run, read left to right
pub fn is_arabic_digit(cp: u32) -> bool {
    (cp >= 0x0660 && cp <= 0x066C) || (cp >= 0x06F0 && cp <= 0x06F9)
}

pub fn is_digit_cp(cp: u32) -> bool {
    (cp >= u32::from(b'0') && cp <= u32::from(b'9')) || is_arabic_digit(cp)
}

// A combining mark drawn over or under a letter (Arabic harakat and hamza, Hebrew points, Latin accents)
pub fn is_mark_cp(cp: u32) -> bool {
    // Indic combining signs (Devanagari to Malayalam, one 128-codepoint block each): candrabindu, anusvara and
    // visarga, nukta, the vowel signs and virama, the stress and length marks -- not the pre-base vowel signs a
    // font draws BEFORE their consonant (i, and e/ai outside Devanagari), which would attach to the wrong letter
    if cp >= 0x0900 && cp <= 0x0D7F {
        let off = (cp - 0x0900) % 0x80;
        let block = (cp - 0x0900) / 0x80;
        if off == 0x3F {
            return false;
        }
        if block > 0 && off >= 0x46 && off <= 0x48 {
            return false;
        }
        return off <= 0x03
            || (off >= 0x3A && off <= 0x4F && off != 0x3D)
            || (off >= 0x51 && off <= 0x57)
            || off == 0x62
            || off == 0x63;
    }
    // Thai vowel and tone marks set above or below the consonant
    if cp == 0x0E31 || (cp >= 0x0E34 && cp <= 0x0E3A) || (cp >= 0x0E47 && cp <= 0x0E4E) {
        return true;
    }
    (cp >= 0x0300 && cp <= 0x036F)
        || (cp >= 0x0591 && cp <= 0x05BD)
        || cp == 0x05BF
        || cp == 0x05C1
        || cp == 0x05C2
        || cp == 0x05C4
        || cp == 0x05C5
        || cp == 0x05C7
        || (cp >= 0x0610 && cp <= 0x061A)
        || (cp >= 0x064B && cp <= 0x065F)
        || cp == 0x0670
        || (cp >= 0x06D6 && cp <= 0x06DC)
        || (cp >= 0x06DF && cp <= 0x06E4)
        || cp == 0x06E7
        || cp == 0x06E8
        || (cp >= 0x06EA && cp <= 0x06ED)
}

pub fn is_ltr_cp(cp: u32) -> bool {
    (cp >= u32::from(b'A') && cp <= u32::from(b'Z'))
        || (cp >= u32::from(b'a') && cp <= u32::from(b'z'))
        || (cp >= 0xC0 && cp <= 0x24F)
        || (cp >= 0x370 && cp <= 0x52F)
}

// A script written without spaces between words: Chinese, Japanese (kana and kanji), Thai, Lao, Khmer, Myanmar,
// and the full-width forms and CJK punctuation that go with them
pub fn is_no_space_cp(cp: u32) -> bool {
    (cp >= 0x0E00 && cp <= 0x0EFF)
        || (cp >= 0x1000 && cp <= 0x109F)
        || (cp >= 0x1780 && cp <= 0x17FF)
        || (cp >= 0x3000 && cp <= 0x30FF)
        || (cp >= 0x3400 && cp <= 0x9FFF)
        || (cp >= 0xF900 && cp <= 0xFAFF)
        || (cp >= 0xFF00 && cp <= 0xFFEF)
}

pub fn last_cp(s: &[u8]) -> u32 {
    if s.is_empty() {
        return 0;
    }
    let mut i: usize = s.len() - 1;
    while i > 0 && (s[i] & 0xC0) == 0x80 {
        i -= 1;
    }
    first_cp(&s[i..])
}

pub fn first_cp(s: &[u8]) -> u32 {
    if s.is_empty() {
        return 0;
    }
    let Some(n) = num::seq_len(s[0]) else { return u32::from(s[0]) };
    if n > s.len() {
        return u32::from(s[0]);
    }
    num::decode1(&s[0..n]).unwrap_or(u32::from(s[0]))
}

// Arabic presentation forms (what a font's reverse cmap often yields) back to the logical letters, and, in text
// that is clearly Arabic, the two letters a font shares with Persian and Urdu (yeh, heh) back to their Arabic code.
#[derive(Clone, Copy, Debug)]
pub struct PForm {
    pub start: u32,
    pub n: u32,
    pub base: u32,
}

const fn pf(start: u32, n: u32, base: u32) -> PForm {
    PForm { start, n, base }
}

pub static PFORMS_B: &[PForm] = &[
    pf(0xFE80, 1, 0x0621), pf(0xFE81, 2, 0x0622), pf(0xFE83, 2, 0x0623),
    pf(0xFE85, 2, 0x0624), pf(0xFE87, 2, 0x0625), pf(0xFE89, 4, 0x0626),
    pf(0xFE8D, 2, 0x0627), pf(0xFE8F, 4, 0x0628), pf(0xFE93, 2, 0x0629),
    pf(0xFE95, 4, 0x062A), pf(0xFE99, 4, 0x062B), pf(0xFE9D, 4, 0x062C),
    pf(0xFEA1, 4, 0x062D), pf(0xFEA5, 4, 0x062E), pf(0xFEA9, 2, 0x062F),
    pf(0xFEAB, 2, 0x0630), pf(0xFEAD, 2, 0x0631), pf(0xFEAF, 2, 0x0632),
    pf(0xFEB1, 4, 0x0633), pf(0xFEB5, 4, 0x0634), pf(0xFEB9, 4, 0x0635),
    pf(0xFEBD, 4, 0x0636), pf(0xFEC1, 4, 0x0637), pf(0xFEC5, 4, 0x0638),
    pf(0xFEC9, 4, 0x0639), pf(0xFECD, 4, 0x063A), pf(0xFED1, 4, 0x0641),
    pf(0xFED5, 4, 0x0642), pf(0xFED9, 4, 0x0643), pf(0xFEDD, 4, 0x0644),
    pf(0xFEE1, 4, 0x0645), pf(0xFEE5, 4, 0x0646), pf(0xFEE9, 4, 0x0647),
    pf(0xFEED, 2, 0x0648), pf(0xFEEF, 2, 0x0649), pf(0xFEF1, 4, 0x064A),
    pf(0xFB56, 4, 0x067E), pf(0xFB7A, 4, 0x0686), pf(0xFB8A, 2, 0x0698),
    pf(0xFB8E, 4, 0x06A9), pf(0xFB92, 4, 0x06AF), pf(0xFBAA, 4, 0x06BE),
    pf(0xFBFC, 4, 0x06CC),
];

// Arabic presentation forms A and B (U+FB50-U+FDFF, U+FE70-U+FEFF) to their letters: the Unicode NFKC
// compatibility mapping, generated from the Unicode database (Python unicodedata 15.1.0).
// (a code point and the UTF-8 text it maps to, in code point order)
pub static PFORMS_NFKC: &[(u32, &str)] = &[
    (0xFB50, "\u{671}"),
    (0xFB51, "\u{671}"),
    (0xFB52, "\u{67B}"),
    (0xFB53, "\u{67B}"),
    (0xFB54, "\u{67B}"),
    (0xFB55, "\u{67B}"),
    (0xFB56, "\u{67E}"),
    (0xFB57, "\u{67E}"),
    (0xFB58, "\u{67E}"),
    (0xFB59, "\u{67E}"),
    (0xFB5A, "\u{680}"),
    (0xFB5B, "\u{680}"),
    (0xFB5C, "\u{680}"),
    (0xFB5D, "\u{680}"),
    (0xFB5E, "\u{67A}"),
    (0xFB5F, "\u{67A}"),
    (0xFB60, "\u{67A}"),
    (0xFB61, "\u{67A}"),
    (0xFB62, "\u{67F}"),
    (0xFB63, "\u{67F}"),
    (0xFB64, "\u{67F}"),
    (0xFB65, "\u{67F}"),
    (0xFB66, "\u{679}"),
    (0xFB67, "\u{679}"),
    (0xFB68, "\u{679}"),
    (0xFB69, "\u{679}"),
    (0xFB6A, "\u{6A4}"),
    (0xFB6B, "\u{6A4}"),
    (0xFB6C, "\u{6A4}"),
    (0xFB6D, "\u{6A4}"),
    (0xFB6E, "\u{6A6}"),
    (0xFB6F, "\u{6A6}"),
    (0xFB70, "\u{6A6}"),
    (0xFB71, "\u{6A6}"),
    (0xFB72, "\u{684}"),
    (0xFB73, "\u{684}"),
    (0xFB74, "\u{684}"),
    (0xFB75, "\u{684}"),
    (0xFB76, "\u{683}"),
    (0xFB77, "\u{683}"),
    (0xFB78, "\u{683}"),
    (0xFB79, "\u{683}"),
    (0xFB7A, "\u{686}"),
    (0xFB7B, "\u{686}"),
    (0xFB7C, "\u{686}"),
    (0xFB7D, "\u{686}"),
    (0xFB7E, "\u{687}"),
    (0xFB7F, "\u{687}"),
    (0xFB80, "\u{687}"),
    (0xFB81, "\u{687}"),
    (0xFB82, "\u{68D}"),
    (0xFB83, "\u{68D}"),
    (0xFB84, "\u{68C}"),
    (0xFB85, "\u{68C}"),
    (0xFB86, "\u{68E}"),
    (0xFB87, "\u{68E}"),
    (0xFB88, "\u{688}"),
    (0xFB89, "\u{688}"),
    (0xFB8A, "\u{698}"),
    (0xFB8B, "\u{698}"),
    (0xFB8C, "\u{691}"),
    (0xFB8D, "\u{691}"),
    (0xFB8E, "\u{6A9}"),
    (0xFB8F, "\u{6A9}"),
    (0xFB90, "\u{6A9}"),
    (0xFB91, "\u{6A9}"),
    (0xFB92, "\u{6AF}"),
    (0xFB93, "\u{6AF}"),
    (0xFB94, "\u{6AF}"),
    (0xFB95, "\u{6AF}"),
    (0xFB96, "\u{6B3}"),
    (0xFB97, "\u{6B3}"),
    (0xFB98, "\u{6B3}"),
    (0xFB99, "\u{6B3}"),
    (0xFB9A, "\u{6B1}"),
    (0xFB9B, "\u{6B1}"),
    (0xFB9C, "\u{6B1}"),
    (0xFB9D, "\u{6B1}"),
    (0xFB9E, "\u{6BA}"),
    (0xFB9F, "\u{6BA}"),
    (0xFBA0, "\u{6BB}"),
    (0xFBA1, "\u{6BB}"),
    (0xFBA2, "\u{6BB}"),
    (0xFBA3, "\u{6BB}"),
    (0xFBA4, "\u{6C0}"),
    (0xFBA5, "\u{6C0}"),
    (0xFBA6, "\u{6C1}"),
    (0xFBA7, "\u{6C1}"),
    (0xFBA8, "\u{6C1}"),
    (0xFBA9, "\u{6C1}"),
    (0xFBAA, "\u{6BE}"),
    (0xFBAB, "\u{6BE}"),
    (0xFBAC, "\u{6BE}"),
    (0xFBAD, "\u{6BE}"),
    (0xFBAE, "\u{6D2}"),
    (0xFBAF, "\u{6D2}"),
    (0xFBB0, "\u{6D3}"),
    (0xFBB1, "\u{6D3}"),
    (0xFBD3, "\u{6AD}"),
    (0xFBD4, "\u{6AD}"),
    (0xFBD5, "\u{6AD}"),
    (0xFBD6, "\u{6AD}"),
    (0xFBD7, "\u{6C7}"),
    (0xFBD8, "\u{6C7}"),
    (0xFBD9, "\u{6C6}"),
    (0xFBDA, "\u{6C6}"),
    (0xFBDB, "\u{6C8}"),
    (0xFBDC, "\u{6C8}"),
    (0xFBDD, "\u{6C7}\u{674}"),
    (0xFBDE, "\u{6CB}"),
    (0xFBDF, "\u{6CB}"),
    (0xFBE0, "\u{6C5}"),
    (0xFBE1, "\u{6C5}"),
    (0xFBE2, "\u{6C9}"),
    (0xFBE3, "\u{6C9}"),
    (0xFBE4, "\u{6D0}"),
    (0xFBE5, "\u{6D0}"),
    (0xFBE6, "\u{6D0}"),
    (0xFBE7, "\u{6D0}"),
    (0xFBE8, "\u{649}"),
    (0xFBE9, "\u{649}"),
    (0xFBEA, "\u{626}\u{627}"),
    (0xFBEB, "\u{626}\u{627}"),
    (0xFBEC, "\u{626}\u{6D5}"),
    (0xFBED, "\u{626}\u{6D5}"),
    (0xFBEE, "\u{626}\u{648}"),
    (0xFBEF, "\u{626}\u{648}"),
    (0xFBF0, "\u{626}\u{6C7}"),
    (0xFBF1, "\u{626}\u{6C7}"),
    (0xFBF2, "\u{626}\u{6C6}"),
    (0xFBF3, "\u{626}\u{6C6}"),
    (0xFBF4, "\u{626}\u{6C8}"),
    (0xFBF5, "\u{626}\u{6C8}"),
    (0xFBF6, "\u{626}\u{6D0}"),
    (0xFBF7, "\u{626}\u{6D0}"),
    (0xFBF8, "\u{626}\u{6D0}"),
    (0xFBF9, "\u{626}\u{649}"),
    (0xFBFA, "\u{626}\u{649}"),
    (0xFBFB, "\u{626}\u{649}"),
    (0xFBFC, "\u{6CC}"),
    (0xFBFD, "\u{6CC}"),
    (0xFBFE, "\u{6CC}"),
    (0xFBFF, "\u{6CC}"),
    (0xFC00, "\u{626}\u{62C}"),
    (0xFC01, "\u{626}\u{62D}"),
    (0xFC02, "\u{626}\u{645}"),
    (0xFC03, "\u{626}\u{649}"),
    (0xFC04, "\u{626}\u{64A}"),
    (0xFC05, "\u{628}\u{62C}"),
    (0xFC06, "\u{628}\u{62D}"),
    (0xFC07, "\u{628}\u{62E}"),
    (0xFC08, "\u{628}\u{645}"),
    (0xFC09, "\u{628}\u{649}"),
    (0xFC0A, "\u{628}\u{64A}"),
    (0xFC0B, "\u{62A}\u{62C}"),
    (0xFC0C, "\u{62A}\u{62D}"),
    (0xFC0D, "\u{62A}\u{62E}"),
    (0xFC0E, "\u{62A}\u{645}"),
    (0xFC0F, "\u{62A}\u{649}"),
    (0xFC10, "\u{62A}\u{64A}"),
    (0xFC11, "\u{62B}\u{62C}"),
    (0xFC12, "\u{62B}\u{645}"),
    (0xFC13, "\u{62B}\u{649}"),
    (0xFC14, "\u{62B}\u{64A}"),
    (0xFC15, "\u{62C}\u{62D}"),
    (0xFC16, "\u{62C}\u{645}"),
    (0xFC17, "\u{62D}\u{62C}"),
    (0xFC18, "\u{62D}\u{645}"),
    (0xFC19, "\u{62E}\u{62C}"),
    (0xFC1A, "\u{62E}\u{62D}"),
    (0xFC1B, "\u{62E}\u{645}"),
    (0xFC1C, "\u{633}\u{62C}"),
    (0xFC1D, "\u{633}\u{62D}"),
    (0xFC1E, "\u{633}\u{62E}"),
    (0xFC1F, "\u{633}\u{645}"),
    (0xFC20, "\u{635}\u{62D}"),
    (0xFC21, "\u{635}\u{645}"),
    (0xFC22, "\u{636}\u{62C}"),
    (0xFC23, "\u{636}\u{62D}"),
    (0xFC24, "\u{636}\u{62E}"),
    (0xFC25, "\u{636}\u{645}"),
    (0xFC26, "\u{637}\u{62D}"),
    (0xFC27, "\u{637}\u{645}"),
    (0xFC28, "\u{638}\u{645}"),
    (0xFC29, "\u{639}\u{62C}"),
    (0xFC2A, "\u{639}\u{645}"),
    (0xFC2B, "\u{63A}\u{62C}"),
    (0xFC2C, "\u{63A}\u{645}"),
    (0xFC2D, "\u{641}\u{62C}"),
    (0xFC2E, "\u{641}\u{62D}"),
    (0xFC2F, "\u{641}\u{62E}"),
    (0xFC30, "\u{641}\u{645}"),
    (0xFC31, "\u{641}\u{649}"),
    (0xFC32, "\u{641}\u{64A}"),
    (0xFC33, "\u{642}\u{62D}"),
    (0xFC34, "\u{642}\u{645}"),
    (0xFC35, "\u{642}\u{649}"),
    (0xFC36, "\u{642}\u{64A}"),
    (0xFC37, "\u{643}\u{627}"),
    (0xFC38, "\u{643}\u{62C}"),
    (0xFC39, "\u{643}\u{62D}"),
    (0xFC3A, "\u{643}\u{62E}"),
    (0xFC3B, "\u{643}\u{644}"),
    (0xFC3C, "\u{643}\u{645}"),
    (0xFC3D, "\u{643}\u{649}"),
    (0xFC3E, "\u{643}\u{64A}"),
    (0xFC3F, "\u{644}\u{62C}"),
    (0xFC40, "\u{644}\u{62D}"),
    (0xFC41, "\u{644}\u{62E}"),
    (0xFC42, "\u{644}\u{645}"),
    (0xFC43, "\u{644}\u{649}"),
    (0xFC44, "\u{644}\u{64A}"),
    (0xFC45, "\u{645}\u{62C}"),
    (0xFC46, "\u{645}\u{62D}"),
    (0xFC47, "\u{645}\u{62E}"),
    (0xFC48, "\u{645}\u{645}"),
    (0xFC49, "\u{645}\u{649}"),
    (0xFC4A, "\u{645}\u{64A}"),
    (0xFC4B, "\u{646}\u{62C}"),
    (0xFC4C, "\u{646}\u{62D}"),
    (0xFC4D, "\u{646}\u{62E}"),
    (0xFC4E, "\u{646}\u{645}"),
    (0xFC4F, "\u{646}\u{649}"),
    (0xFC50, "\u{646}\u{64A}"),
    (0xFC51, "\u{647}\u{62C}"),
    (0xFC52, "\u{647}\u{645}"),
    (0xFC53, "\u{647}\u{649}"),
    (0xFC54, "\u{647}\u{64A}"),
    (0xFC55, "\u{64A}\u{62C}"),
    (0xFC56, "\u{64A}\u{62D}"),
    (0xFC57, "\u{64A}\u{62E}"),
    (0xFC58, "\u{64A}\u{645}"),
    (0xFC59, "\u{64A}\u{649}"),
    (0xFC5A, "\u{64A}\u{64A}"),
    (0xFC5B, "\u{630}\u{670}"),
    (0xFC5C, "\u{631}\u{670}"),
    (0xFC5D, "\u{649}\u{670}"),
    (0xFC5E, "\u{20}\u{64C}\u{651}"),
    (0xFC5F, "\u{20}\u{64D}\u{651}"),
    (0xFC60, "\u{20}\u{64E}\u{651}"),
    (0xFC61, "\u{20}\u{64F}\u{651}"),
    (0xFC62, "\u{20}\u{650}\u{651}"),
    (0xFC63, "\u{20}\u{651}\u{670}"),
    (0xFC64, "\u{626}\u{631}"),
    (0xFC65, "\u{626}\u{632}"),
    (0xFC66, "\u{626}\u{645}"),
    (0xFC67, "\u{626}\u{646}"),
    (0xFC68, "\u{626}\u{649}"),
    (0xFC69, "\u{626}\u{64A}"),
    (0xFC6A, "\u{628}\u{631}"),
    (0xFC6B, "\u{628}\u{632}"),
    (0xFC6C, "\u{628}\u{645}"),
    (0xFC6D, "\u{628}\u{646}"),
    (0xFC6E, "\u{628}\u{649}"),
    (0xFC6F, "\u{628}\u{64A}"),
    (0xFC70, "\u{62A}\u{631}"),
    (0xFC71, "\u{62A}\u{632}"),
    (0xFC72, "\u{62A}\u{645}"),
    (0xFC73, "\u{62A}\u{646}"),
    (0xFC74, "\u{62A}\u{649}"),
    (0xFC75, "\u{62A}\u{64A}"),
    (0xFC76, "\u{62B}\u{631}"),
    (0xFC77, "\u{62B}\u{632}"),
    (0xFC78, "\u{62B}\u{645}"),
    (0xFC79, "\u{62B}\u{646}"),
    (0xFC7A, "\u{62B}\u{649}"),
    (0xFC7B, "\u{62B}\u{64A}"),
    (0xFC7C, "\u{641}\u{649}"),
    (0xFC7D, "\u{641}\u{64A}"),
    (0xFC7E, "\u{642}\u{649}"),
    (0xFC7F, "\u{642}\u{64A}"),
    (0xFC80, "\u{643}\u{627}"),
    (0xFC81, "\u{643}\u{644}"),
    (0xFC82, "\u{643}\u{645}"),
    (0xFC83, "\u{643}\u{649}"),
    (0xFC84, "\u{643}\u{64A}"),
    (0xFC85, "\u{644}\u{645}"),
    (0xFC86, "\u{644}\u{649}"),
    (0xFC87, "\u{644}\u{64A}"),
    (0xFC88, "\u{645}\u{627}"),
    (0xFC89, "\u{645}\u{645}"),
    (0xFC8A, "\u{646}\u{631}"),
    (0xFC8B, "\u{646}\u{632}"),
    (0xFC8C, "\u{646}\u{645}"),
    (0xFC8D, "\u{646}\u{646}"),
    (0xFC8E, "\u{646}\u{649}"),
    (0xFC8F, "\u{646}\u{64A}"),
    (0xFC90, "\u{649}\u{670}"),
    (0xFC91, "\u{64A}\u{631}"),
    (0xFC92, "\u{64A}\u{632}"),
    (0xFC93, "\u{64A}\u{645}"),
    (0xFC94, "\u{64A}\u{646}"),
    (0xFC95, "\u{64A}\u{649}"),
    (0xFC96, "\u{64A}\u{64A}"),
    (0xFC97, "\u{626}\u{62C}"),
    (0xFC98, "\u{626}\u{62D}"),
    (0xFC99, "\u{626}\u{62E}"),
    (0xFC9A, "\u{626}\u{645}"),
    (0xFC9B, "\u{626}\u{647}"),
    (0xFC9C, "\u{628}\u{62C}"),
    (0xFC9D, "\u{628}\u{62D}"),
    (0xFC9E, "\u{628}\u{62E}"),
    (0xFC9F, "\u{628}\u{645}"),
    (0xFCA0, "\u{628}\u{647}"),
    (0xFCA1, "\u{62A}\u{62C}"),
    (0xFCA2, "\u{62A}\u{62D}"),
    (0xFCA3, "\u{62A}\u{62E}"),
    (0xFCA4, "\u{62A}\u{645}"),
    (0xFCA5, "\u{62A}\u{647}"),
    (0xFCA6, "\u{62B}\u{645}"),
    (0xFCA7, "\u{62C}\u{62D}"),
    (0xFCA8, "\u{62C}\u{645}"),
    (0xFCA9, "\u{62D}\u{62C}"),
    (0xFCAA, "\u{62D}\u{645}"),
    (0xFCAB, "\u{62E}\u{62C}"),
    (0xFCAC, "\u{62E}\u{645}"),
    (0xFCAD, "\u{633}\u{62C}"),
    (0xFCAE, "\u{633}\u{62D}"),
    (0xFCAF, "\u{633}\u{62E}"),
    (0xFCB0, "\u{633}\u{645}"),
    (0xFCB1, "\u{635}\u{62D}"),
    (0xFCB2, "\u{635}\u{62E}"),
    (0xFCB3, "\u{635}\u{645}"),
    (0xFCB4, "\u{636}\u{62C}"),
    (0xFCB5, "\u{636}\u{62D}"),
    (0xFCB6, "\u{636}\u{62E}"),
    (0xFCB7, "\u{636}\u{645}"),
    (0xFCB8, "\u{637}\u{62D}"),
    (0xFCB9, "\u{638}\u{645}"),
    (0xFCBA, "\u{639}\u{62C}"),
    (0xFCBB, "\u{639}\u{645}"),
    (0xFCBC, "\u{63A}\u{62C}"),
    (0xFCBD, "\u{63A}\u{645}"),
    (0xFCBE, "\u{641}\u{62C}"),
    (0xFCBF, "\u{641}\u{62D}"),
    (0xFCC0, "\u{641}\u{62E}"),
    (0xFCC1, "\u{641}\u{645}"),
    (0xFCC2, "\u{642}\u{62D}"),
    (0xFCC3, "\u{642}\u{645}"),
    (0xFCC4, "\u{643}\u{62C}"),
    (0xFCC5, "\u{643}\u{62D}"),
    (0xFCC6, "\u{643}\u{62E}"),
    (0xFCC7, "\u{643}\u{644}"),
    (0xFCC8, "\u{643}\u{645}"),
    (0xFCC9, "\u{644}\u{62C}"),
    (0xFCCA, "\u{644}\u{62D}"),
    (0xFCCB, "\u{644}\u{62E}"),
    (0xFCCC, "\u{644}\u{645}"),
    (0xFCCD, "\u{644}\u{647}"),
    (0xFCCE, "\u{645}\u{62C}"),
    (0xFCCF, "\u{645}\u{62D}"),
    (0xFCD0, "\u{645}\u{62E}"),
    (0xFCD1, "\u{645}\u{645}"),
    (0xFCD2, "\u{646}\u{62C}"),
    (0xFCD3, "\u{646}\u{62D}"),
    (0xFCD4, "\u{646}\u{62E}"),
    (0xFCD5, "\u{646}\u{645}"),
    (0xFCD6, "\u{646}\u{647}"),
    (0xFCD7, "\u{647}\u{62C}"),
    (0xFCD8, "\u{647}\u{645}"),
    (0xFCD9, "\u{647}\u{670}"),
    (0xFCDA, "\u{64A}\u{62C}"),
    (0xFCDB, "\u{64A}\u{62D}"),
    (0xFCDC, "\u{64A}\u{62E}"),
    (0xFCDD, "\u{64A}\u{645}"),
    (0xFCDE, "\u{64A}\u{647}"),
    (0xFCDF, "\u{626}\u{645}"),
    (0xFCE0, "\u{626}\u{647}"),
    (0xFCE1, "\u{628}\u{645}"),
    (0xFCE2, "\u{628}\u{647}"),
    (0xFCE3, "\u{62A}\u{645}"),
    (0xFCE4, "\u{62A}\u{647}"),
    (0xFCE5, "\u{62B}\u{645}"),
    (0xFCE6, "\u{62B}\u{647}"),
    (0xFCE7, "\u{633}\u{645}"),
    (0xFCE8, "\u{633}\u{647}"),
    (0xFCE9, "\u{634}\u{645}"),
    (0xFCEA, "\u{634}\u{647}"),
    (0xFCEB, "\u{643}\u{644}"),
    (0xFCEC, "\u{643}\u{645}"),
    (0xFCED, "\u{644}\u{645}"),
    (0xFCEE, "\u{646}\u{645}"),
    (0xFCEF, "\u{646}\u{647}"),
    (0xFCF0, "\u{64A}\u{645}"),
    (0xFCF1, "\u{64A}\u{647}"),
    (0xFCF2, "\u{640}\u{64E}\u{651}"),
    (0xFCF3, "\u{640}\u{64F}\u{651}"),
    (0xFCF4, "\u{640}\u{650}\u{651}"),
    (0xFCF5, "\u{637}\u{649}"),
    (0xFCF6, "\u{637}\u{64A}"),
    (0xFCF7, "\u{639}\u{649}"),
    (0xFCF8, "\u{639}\u{64A}"),
    (0xFCF9, "\u{63A}\u{649}"),
    (0xFCFA, "\u{63A}\u{64A}"),
    (0xFCFB, "\u{633}\u{649}"),
    (0xFCFC, "\u{633}\u{64A}"),
    (0xFCFD, "\u{634}\u{649}"),
    (0xFCFE, "\u{634}\u{64A}"),
    (0xFCFF, "\u{62D}\u{649}"),
    (0xFD00, "\u{62D}\u{64A}"),
    (0xFD01, "\u{62C}\u{649}"),
    (0xFD02, "\u{62C}\u{64A}"),
    (0xFD03, "\u{62E}\u{649}"),
    (0xFD04, "\u{62E}\u{64A}"),
    (0xFD05, "\u{635}\u{649}"),
    (0xFD06, "\u{635}\u{64A}"),
    (0xFD07, "\u{636}\u{649}"),
    (0xFD08, "\u{636}\u{64A}"),
    (0xFD09, "\u{634}\u{62C}"),
    (0xFD0A, "\u{634}\u{62D}"),
    (0xFD0B, "\u{634}\u{62E}"),
    (0xFD0C, "\u{634}\u{645}"),
    (0xFD0D, "\u{634}\u{631}"),
    (0xFD0E, "\u{633}\u{631}"),
    (0xFD0F, "\u{635}\u{631}"),
    (0xFD10, "\u{636}\u{631}"),
    (0xFD11, "\u{637}\u{649}"),
    (0xFD12, "\u{637}\u{64A}"),
    (0xFD13, "\u{639}\u{649}"),
    (0xFD14, "\u{639}\u{64A}"),
    (0xFD15, "\u{63A}\u{649}"),
    (0xFD16, "\u{63A}\u{64A}"),
    (0xFD17, "\u{633}\u{649}"),
    (0xFD18, "\u{633}\u{64A}"),
    (0xFD19, "\u{634}\u{649}"),
    (0xFD1A, "\u{634}\u{64A}"),
    (0xFD1B, "\u{62D}\u{649}"),
    (0xFD1C, "\u{62D}\u{64A}"),
    (0xFD1D, "\u{62C}\u{649}"),
    (0xFD1E, "\u{62C}\u{64A}"),
    (0xFD1F, "\u{62E}\u{649}"),
    (0xFD20, "\u{62E}\u{64A}"),
    (0xFD21, "\u{635}\u{649}"),
    (0xFD22, "\u{635}\u{64A}"),
    (0xFD23, "\u{636}\u{649}"),
    (0xFD24, "\u{636}\u{64A}"),
    (0xFD25, "\u{634}\u{62C}"),
    (0xFD26, "\u{634}\u{62D}"),
    (0xFD27, "\u{634}\u{62E}"),
    (0xFD28, "\u{634}\u{645}"),
    (0xFD29, "\u{634}\u{631}"),
    (0xFD2A, "\u{633}\u{631}"),
    (0xFD2B, "\u{635}\u{631}"),
    (0xFD2C, "\u{636}\u{631}"),
    (0xFD2D, "\u{634}\u{62C}"),
    (0xFD2E, "\u{634}\u{62D}"),
    (0xFD2F, "\u{634}\u{62E}"),
    (0xFD30, "\u{634}\u{645}"),
    (0xFD31, "\u{633}\u{647}"),
    (0xFD32, "\u{634}\u{647}"),
    (0xFD33, "\u{637}\u{645}"),
    (0xFD34, "\u{633}\u{62C}"),
    (0xFD35, "\u{633}\u{62D}"),
    (0xFD36, "\u{633}\u{62E}"),
    (0xFD37, "\u{634}\u{62C}"),
    (0xFD38, "\u{634}\u{62D}"),
    (0xFD39, "\u{634}\u{62E}"),
    (0xFD3A, "\u{637}\u{645}"),
    (0xFD3B, "\u{638}\u{645}"),
    (0xFD3C, "\u{627}\u{64B}"),
    (0xFD3D, "\u{627}\u{64B}"),
    (0xFD50, "\u{62A}\u{62C}\u{645}"),
    (0xFD51, "\u{62A}\u{62D}\u{62C}"),
    (0xFD52, "\u{62A}\u{62D}\u{62C}"),
    (0xFD53, "\u{62A}\u{62D}\u{645}"),
    (0xFD54, "\u{62A}\u{62E}\u{645}"),
    (0xFD55, "\u{62A}\u{645}\u{62C}"),
    (0xFD56, "\u{62A}\u{645}\u{62D}"),
    (0xFD57, "\u{62A}\u{645}\u{62E}"),
    (0xFD58, "\u{62C}\u{645}\u{62D}"),
    (0xFD59, "\u{62C}\u{645}\u{62D}"),
    (0xFD5A, "\u{62D}\u{645}\u{64A}"),
    (0xFD5B, "\u{62D}\u{645}\u{649}"),
    (0xFD5C, "\u{633}\u{62D}\u{62C}"),
    (0xFD5D, "\u{633}\u{62C}\u{62D}"),
    (0xFD5E, "\u{633}\u{62C}\u{649}"),
    (0xFD5F, "\u{633}\u{645}\u{62D}"),
    (0xFD60, "\u{633}\u{645}\u{62D}"),
    (0xFD61, "\u{633}\u{645}\u{62C}"),
    (0xFD62, "\u{633}\u{645}\u{645}"),
    (0xFD63, "\u{633}\u{645}\u{645}"),
    (0xFD64, "\u{635}\u{62D}\u{62D}"),
    (0xFD65, "\u{635}\u{62D}\u{62D}"),
    (0xFD66, "\u{635}\u{645}\u{645}"),
    (0xFD67, "\u{634}\u{62D}\u{645}"),
    (0xFD68, "\u{634}\u{62D}\u{645}"),
    (0xFD69, "\u{634}\u{62C}\u{64A}"),
    (0xFD6A, "\u{634}\u{645}\u{62E}"),
    (0xFD6B, "\u{634}\u{645}\u{62E}"),
    (0xFD6C, "\u{634}\u{645}\u{645}"),
    (0xFD6D, "\u{634}\u{645}\u{645}"),
    (0xFD6E, "\u{636}\u{62D}\u{649}"),
    (0xFD6F, "\u{636}\u{62E}\u{645}"),
    (0xFD70, "\u{636}\u{62E}\u{645}"),
    (0xFD71, "\u{637}\u{645}\u{62D}"),
    (0xFD72, "\u{637}\u{645}\u{62D}"),
    (0xFD73, "\u{637}\u{645}\u{645}"),
    (0xFD74, "\u{637}\u{645}\u{64A}"),
    (0xFD75, "\u{639}\u{62C}\u{645}"),
    (0xFD76, "\u{639}\u{645}\u{645}"),
    (0xFD77, "\u{639}\u{645}\u{645}"),
    (0xFD78, "\u{639}\u{645}\u{649}"),
    (0xFD79, "\u{63A}\u{645}\u{645}"),
    (0xFD7A, "\u{63A}\u{645}\u{64A}"),
    (0xFD7B, "\u{63A}\u{645}\u{649}"),
    (0xFD7C, "\u{641}\u{62E}\u{645}"),
    (0xFD7D, "\u{641}\u{62E}\u{645}"),
    (0xFD7E, "\u{642}\u{645}\u{62D}"),
    (0xFD7F, "\u{642}\u{645}\u{645}"),
    (0xFD80, "\u{644}\u{62D}\u{645}"),
    (0xFD81, "\u{644}\u{62D}\u{64A}"),
    (0xFD82, "\u{644}\u{62D}\u{649}"),
    (0xFD83, "\u{644}\u{62C}\u{62C}"),
    (0xFD84, "\u{644}\u{62C}\u{62C}"),
    (0xFD85, "\u{644}\u{62E}\u{645}"),
    (0xFD86, "\u{644}\u{62E}\u{645}"),
    (0xFD87, "\u{644}\u{645}\u{62D}"),
    (0xFD88, "\u{644}\u{645}\u{62D}"),
    (0xFD89, "\u{645}\u{62D}\u{62C}"),
    (0xFD8A, "\u{645}\u{62D}\u{645}"),
    (0xFD8B, "\u{645}\u{62D}\u{64A}"),
    (0xFD8C, "\u{645}\u{62C}\u{62D}"),
    (0xFD8D, "\u{645}\u{62C}\u{645}"),
    (0xFD8E, "\u{645}\u{62E}\u{62C}"),
    (0xFD8F, "\u{645}\u{62E}\u{645}"),
    (0xFD92, "\u{645}\u{62C}\u{62E}"),
    (0xFD93, "\u{647}\u{645}\u{62C}"),
    (0xFD94, "\u{647}\u{645}\u{645}"),
    (0xFD95, "\u{646}\u{62D}\u{645}"),
    (0xFD96, "\u{646}\u{62D}\u{649}"),
    (0xFD97, "\u{646}\u{62C}\u{645}"),
    (0xFD98, "\u{646}\u{62C}\u{645}"),
    (0xFD99, "\u{646}\u{62C}\u{649}"),
    (0xFD9A, "\u{646}\u{645}\u{64A}"),
    (0xFD9B, "\u{646}\u{645}\u{649}"),
    (0xFD9C, "\u{64A}\u{645}\u{645}"),
    (0xFD9D, "\u{64A}\u{645}\u{645}"),
    (0xFD9E, "\u{628}\u{62E}\u{64A}"),
    (0xFD9F, "\u{62A}\u{62C}\u{64A}"),
    (0xFDA0, "\u{62A}\u{62C}\u{649}"),
    (0xFDA1, "\u{62A}\u{62E}\u{64A}"),
    (0xFDA2, "\u{62A}\u{62E}\u{649}"),
    (0xFDA3, "\u{62A}\u{645}\u{64A}"),
    (0xFDA4, "\u{62A}\u{645}\u{649}"),
    (0xFDA5, "\u{62C}\u{645}\u{64A}"),
    (0xFDA6, "\u{62C}\u{62D}\u{649}"),
    (0xFDA7, "\u{62C}\u{645}\u{649}"),
    (0xFDA8, "\u{633}\u{62E}\u{649}"),
    (0xFDA9, "\u{635}\u{62D}\u{64A}"),
    (0xFDAA, "\u{634}\u{62D}\u{64A}"),
    (0xFDAB, "\u{636}\u{62D}\u{64A}"),
    (0xFDAC, "\u{644}\u{62C}\u{64A}"),
    (0xFDAD, "\u{644}\u{645}\u{64A}"),
    (0xFDAE, "\u{64A}\u{62D}\u{64A}"),
    (0xFDAF, "\u{64A}\u{62C}\u{64A}"),
    (0xFDB0, "\u{64A}\u{645}\u{64A}"),
    (0xFDB1, "\u{645}\u{645}\u{64A}"),
    (0xFDB2, "\u{642}\u{645}\u{64A}"),
    (0xFDB3, "\u{646}\u{62D}\u{64A}"),
    (0xFDB4, "\u{642}\u{645}\u{62D}"),
    (0xFDB5, "\u{644}\u{62D}\u{645}"),
    (0xFDB6, "\u{639}\u{645}\u{64A}"),
    (0xFDB7, "\u{643}\u{645}\u{64A}"),
    (0xFDB8, "\u{646}\u{62C}\u{62D}"),
    (0xFDB9, "\u{645}\u{62E}\u{64A}"),
    (0xFDBA, "\u{644}\u{62C}\u{645}"),
    (0xFDBB, "\u{643}\u{645}\u{645}"),
    (0xFDBC, "\u{644}\u{62C}\u{645}"),
    (0xFDBD, "\u{646}\u{62C}\u{62D}"),
    (0xFDBE, "\u{62C}\u{62D}\u{64A}"),
    (0xFDBF, "\u{62D}\u{62C}\u{64A}"),
    (0xFDC0, "\u{645}\u{62C}\u{64A}"),
    (0xFDC1, "\u{641}\u{645}\u{64A}"),
    (0xFDC2, "\u{628}\u{62D}\u{64A}"),
    (0xFDC3, "\u{643}\u{645}\u{645}"),
    (0xFDC4, "\u{639}\u{62C}\u{645}"),
    (0xFDC5, "\u{635}\u{645}\u{645}"),
    (0xFDC6, "\u{633}\u{62E}\u{64A}"),
    (0xFDC7, "\u{646}\u{62C}\u{64A}"),
    (0xFDF0, "\u{635}\u{644}\u{6D2}"),
    (0xFDF1, "\u{642}\u{644}\u{6D2}"),
    (0xFDF2, "\u{627}\u{644}\u{644}\u{647}"),
    (0xFDF3, "\u{627}\u{643}\u{628}\u{631}"),
    (0xFDF4, "\u{645}\u{62D}\u{645}\u{62F}"),
    (0xFDF5, "\u{635}\u{644}\u{639}\u{645}"),
    (0xFDF6, "\u{631}\u{633}\u{648}\u{644}"),
    (0xFDF7, "\u{639}\u{644}\u{64A}\u{647}"),
    (0xFDF8, "\u{648}\u{633}\u{644}\u{645}"),
    (0xFDF9, "\u{635}\u{644}\u{649}"),
    (0xFDFA, "\u{635}\u{644}\u{649}\u{20}\u{627}\u{644}\u{644}\u{647}\u{20}\u{639}\u{644}\u{64A}\u{647}\u{20}\u{648}\u{633}\u{644}\u{645}"),
    (0xFDFB, "\u{62C}\u{644}\u{20}\u{62C}\u{644}\u{627}\u{644}\u{647}"),
    (0xFDFC, "\u{631}\u{6CC}\u{627}\u{644}"),
    (0xFE70, "\u{20}\u{64B}"),
    (0xFE71, "\u{640}\u{64B}"),
    (0xFE72, "\u{20}\u{64C}"),
    (0xFE74, "\u{20}\u{64D}"),
    (0xFE76, "\u{20}\u{64E}"),
    (0xFE77, "\u{640}\u{64E}"),
    (0xFE78, "\u{20}\u{64F}"),
    (0xFE79, "\u{640}\u{64F}"),
    (0xFE7A, "\u{20}\u{650}"),
    (0xFE7B, "\u{640}\u{650}"),
    (0xFE7C, "\u{20}\u{651}"),
    (0xFE7D, "\u{640}\u{651}"),
    (0xFE7E, "\u{20}\u{652}"),
    (0xFE7F, "\u{640}\u{652}"),
    (0xFE80, "\u{621}"),
    (0xFE81, "\u{622}"),
    (0xFE82, "\u{622}"),
    (0xFE83, "\u{623}"),
    (0xFE84, "\u{623}"),
    (0xFE85, "\u{624}"),
    (0xFE86, "\u{624}"),
    (0xFE87, "\u{625}"),
    (0xFE88, "\u{625}"),
    (0xFE89, "\u{626}"),
    (0xFE8A, "\u{626}"),
    (0xFE8B, "\u{626}"),
    (0xFE8C, "\u{626}"),
    (0xFE8D, "\u{627}"),
    (0xFE8E, "\u{627}"),
    (0xFE8F, "\u{628}"),
    (0xFE90, "\u{628}"),
    (0xFE91, "\u{628}"),
    (0xFE92, "\u{628}"),
    (0xFE93, "\u{629}"),
    (0xFE94, "\u{629}"),
    (0xFE95, "\u{62A}"),
    (0xFE96, "\u{62A}"),
    (0xFE97, "\u{62A}"),
    (0xFE98, "\u{62A}"),
    (0xFE99, "\u{62B}"),
    (0xFE9A, "\u{62B}"),
    (0xFE9B, "\u{62B}"),
    (0xFE9C, "\u{62B}"),
    (0xFE9D, "\u{62C}"),
    (0xFE9E, "\u{62C}"),
    (0xFE9F, "\u{62C}"),
    (0xFEA0, "\u{62C}"),
    (0xFEA1, "\u{62D}"),
    (0xFEA2, "\u{62D}"),
    (0xFEA3, "\u{62D}"),
    (0xFEA4, "\u{62D}"),
    (0xFEA5, "\u{62E}"),
    (0xFEA6, "\u{62E}"),
    (0xFEA7, "\u{62E}"),
    (0xFEA8, "\u{62E}"),
    (0xFEA9, "\u{62F}"),
    (0xFEAA, "\u{62F}"),
    (0xFEAB, "\u{630}"),
    (0xFEAC, "\u{630}"),
    (0xFEAD, "\u{631}"),
    (0xFEAE, "\u{631}"),
    (0xFEAF, "\u{632}"),
    (0xFEB0, "\u{632}"),
    (0xFEB1, "\u{633}"),
    (0xFEB2, "\u{633}"),
    (0xFEB3, "\u{633}"),
    (0xFEB4, "\u{633}"),
    (0xFEB5, "\u{634}"),
    (0xFEB6, "\u{634}"),
    (0xFEB7, "\u{634}"),
    (0xFEB8, "\u{634}"),
    (0xFEB9, "\u{635}"),
    (0xFEBA, "\u{635}"),
    (0xFEBB, "\u{635}"),
    (0xFEBC, "\u{635}"),
    (0xFEBD, "\u{636}"),
    (0xFEBE, "\u{636}"),
    (0xFEBF, "\u{636}"),
    (0xFEC0, "\u{636}"),
    (0xFEC1, "\u{637}"),
    (0xFEC2, "\u{637}"),
    (0xFEC3, "\u{637}"),
    (0xFEC4, "\u{637}"),
    (0xFEC5, "\u{638}"),
    (0xFEC6, "\u{638}"),
    (0xFEC7, "\u{638}"),
    (0xFEC8, "\u{638}"),
    (0xFEC9, "\u{639}"),
    (0xFECA, "\u{639}"),
    (0xFECB, "\u{639}"),
    (0xFECC, "\u{639}"),
    (0xFECD, "\u{63A}"),
    (0xFECE, "\u{63A}"),
    (0xFECF, "\u{63A}"),
    (0xFED0, "\u{63A}"),
    (0xFED1, "\u{641}"),
    (0xFED2, "\u{641}"),
    (0xFED3, "\u{641}"),
    (0xFED4, "\u{641}"),
    (0xFED5, "\u{642}"),
    (0xFED6, "\u{642}"),
    (0xFED7, "\u{642}"),
    (0xFED8, "\u{642}"),
    (0xFED9, "\u{643}"),
    (0xFEDA, "\u{643}"),
    (0xFEDB, "\u{643}"),
    (0xFEDC, "\u{643}"),
    (0xFEDD, "\u{644}"),
    (0xFEDE, "\u{644}"),
    (0xFEDF, "\u{644}"),
    (0xFEE0, "\u{644}"),
    (0xFEE1, "\u{645}"),
    (0xFEE2, "\u{645}"),
    (0xFEE3, "\u{645}"),
    (0xFEE4, "\u{645}"),
    (0xFEE5, "\u{646}"),
    (0xFEE6, "\u{646}"),
    (0xFEE7, "\u{646}"),
    (0xFEE8, "\u{646}"),
    (0xFEE9, "\u{647}"),
    (0xFEEA, "\u{647}"),
    (0xFEEB, "\u{647}"),
    (0xFEEC, "\u{647}"),
    (0xFEED, "\u{648}"),
    (0xFEEE, "\u{648}"),
    (0xFEEF, "\u{649}"),
    (0xFEF0, "\u{649}"),
    (0xFEF1, "\u{64A}"),
    (0xFEF2, "\u{64A}"),
    (0xFEF3, "\u{64A}"),
    (0xFEF4, "\u{64A}"),
    (0xFEF5, "\u{644}\u{622}"),
    (0xFEF6, "\u{644}\u{622}"),
    (0xFEF7, "\u{644}\u{623}"),
    (0xFEF8, "\u{644}\u{623}"),
    (0xFEF9, "\u{644}\u{625}"),
    (0xFEFA, "\u{644}\u{625}"),
    (0xFEFB, "\u{644}\u{627}"),
    (0xFEFC, "\u{644}\u{627}"),
];

pub fn pform_of(cp: u32) -> Option<&'static str> {
    let mut lo: usize = 0;
    let mut hi: usize = PFORMS_NFKC.len();
    while lo < hi {
        let m = (lo + hi) / 2;
        if PFORMS_NFKC[m].0 == cp {
            return Some(PFORMS_NFKC[m].1);
        }
        if PFORMS_NFKC[m].0 < cp {
            lo = m + 1;
        } else {
            hi = m;
        }
    }
    None
}

pub fn arabic_logical(t: &[u8]) -> Vec<u8> {
    let mut cps: Vec<u32> = Vec::new();
    let Some(it) = num::cps(t) else { return t.to_vec() };
    for cp0 in it {
        let mut cp = cp0;
        if let Some(to) = pform_of(cp) {
            // (the table's texts are &str, always UTF-8: the Zig's `catch continue` on them never fires)
            let it2 = to.chars().map(u32::from);
            // (the spacing diacritic ligatures, U+FC5E..U+FC62, decompose to a space and marks: the marks alone)
            let spacing_mark = cp >= 0xFC5E && cp <= 0xFC63;
            for c2 in it2 {
                if spacing_mark && c2 == 0x20 {
                    continue;
                }
                cps.push(c2);
            }
            continue;
        }
        if cp >= 0xFEF5 && cp <= 0xFEFC {
            // lam with alef: two letters
            cps.push(0x0644);
            cps.push(match (cp - 0xFEF5) / 2 {
                0 => 0x0622,
                1 => 0x0623,
                2 => 0x0625,
                _ => 0x0627,
            });
            continue;
        }
        for form in PFORMS_B {
            if cp >= form.start && cp < form.start + form.n {
                cp = form.base;
                break;
            }
        }
        cps.push(cp);
    }
    // Arabic text: teh marbuta or Arabic kaf present, and no letter specific to Persian or Urdu
    let mut arabic = false;
    let mut persian = false;
    for &cp in &cps {
        if cp == 0x0629 || cp == 0x0643 {
            arabic = true;
        }
        match cp {
            0x067E | 0x0686 | 0x0698 | 0x06AF | 0x06A9 | 0x06D2 | 0x0679 | 0x0688 | 0x0691 | 0x06BA => persian = true,
            _ => {}
        }
    }
    let mut out: Vec<u8> = Vec::new();
    for &cp0 in &cps {
        let mut cp = cp0;
        if arabic && !persian {
            if cp == 0x06CC {
                cp = 0x064A;
            }
            if cp == 0x06BE {
                cp = 0x0647;
            }
        }
        // (utf8Encode `catch continue`: a code point that is no character appends nothing)
        let _ = num::push_cp(&mut out, cp);
    }
    out
}

pub fn arabic_doc_fix(blocks: &mut [Block]) {
    let mut arabic = false;
    let mut persian = false;
    let mut urdu = false;
    let mut script = false;
    for b in blocks.iter() {
        let Some(it) = num::cps(&b.text) else { continue };
        for cp in it {
            if cp >= 0x0620 && cp <= 0x06FF {
                script = true;
            }
            if cp == 0x0629 || cp == 0x0643 {
                arabic = true;
            }
            match cp {
                0x067E | 0x0686 | 0x0698 | 0x06AF | 0x06A9 => persian = true,
                0x06D2 | 0x0679 | 0x0688 | 0x0691 | 0x06BA | 0x06C1 => urdu = true,
                _ => {}
            }
        }
    }
    // a font draws heh in its initial and medial forms with the glyph it shares with U+06BE, which only Urdu writes
    if script && !urdu {
        for b in blocks.iter_mut() {
            for row in b.rows.iter_mut() {
                for c in row.iter_mut() {
                    if num::index_of(c, "\u{06BE}".as_bytes()).is_some() {
                        let nt = num::replace_all(c, "\u{06BE}".as_bytes(), "\u{0647}".as_bytes());
                        *c = nt;
                    }
                }
            }
            if num::index_of(&b.text, "\u{06BE}".as_bytes()).is_some() {
                let nt = num::replace_all(&b.text, "\u{06BE}".as_bytes(), "\u{0647}".as_bytes());
                b.text = nt;
            }
        }
    }
    // a Persian page writes the Extended digits; the glyphs it shares with the Arabic-Indic ones read as those
    if persian && !urdu && !arabic {
        for b in blocks.iter_mut() {
            for row in b.rows.iter_mut() {
                for c in row.iter_mut() {
                    let nt = persian_digits(c);
                    *c = nt;
                }
            }
            let nt = persian_digits(&b.text);
            b.text = nt;
        }
    }
    if !arabic || persian || urdu {
        return;
    }
    for b in blocks.iter_mut() {
        for row in b.rows.iter_mut() {
            for c in row.iter_mut() {
                if num::index_of(c, "\u{06CC}".as_bytes()).is_none() && num::index_of(c, "\u{06BE}".as_bytes()).is_none() {
                    continue;
                }
                let t = num::replace_all(c, "\u{06CC}".as_bytes(), "\u{064A}".as_bytes());
                *c = num::replace_all(&t, "\u{06BE}".as_bytes(), "\u{0647}".as_bytes());
            }
        }
        if num::index_of(&b.text, "\u{06CC}".as_bytes()).is_none() && num::index_of(&b.text, "\u{06BE}".as_bytes()).is_none() {
            continue;
        }
        let mut t = num::replace_all(&b.text, "\u{06CC}".as_bytes(), "\u{064A}".as_bytes());
        t = num::replace_all(&t, "\u{06BE}".as_bytes(), "\u{0647}".as_bytes());
        b.text = t;
    }
}

pub fn is_greek_letter(cp: u32) -> bool {
    (cp >= 0x0386 && cp <= 0x03CE) || (cp >= 0x1F00 && cp <= 0x1FFC)
}

pub fn greek_mu(t: &[u8]) -> Vec<u8> {
    if num::index_of(t, "\u{00B5}".as_bytes()).is_none() {
        return t.to_vec();
    }
    let Some(it) = num::cps(t) else { return t.to_vec() };
    let cps: Vec<u32> = it.collect();
    let mut out: Vec<u8> = Vec::new();
    for (i, &cp) in cps.iter().enumerate() {
        let mut c = cp;
        if cp == 0x00B5 {
            let before = i > 0 && is_greek_letter(cps[i - 1]);
            let after = i + 1 < cps.len() && is_greek_letter(cps[i + 1]);
            if before || after {
                c = 0x03BC;
            }
        }
        // (utf8Encode `catch 0`: nothing appended)
        let _ = num::push_cp(&mut out, c);
    }
    out
}

// A section row: one text repeated in every cell (a heading spanning the table)
pub fn is_section_row(row: &[Vec<u8>]) -> bool {
    if row.len() < 2 || row[0].is_empty() {
        return false;
    }
    for c in &row[1..] {
        if *c != row[0] {
            return false;
        }
    }
    true
}

// A decimal digit of a script other than Latin: the ten digits that start at each of these code points
pub fn is_script_digit(cp: u32) -> bool {
    const ZEROS: &[u32] = &[
        0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0DE6, 0x0E50,
        0x0ED0, 0x0F20, 0x1040, 0x17E0, 0x1810, 0xFF10,
    ];
    for &z in ZEROS {
        if cp >= z && cp <= z + 9 {
            return true;
        }
    }
    if cp >= 0x1369 && cp <= 0x137B {
        return true; // (Ethiopic digits one to nine, tens ten to ninety)
    }
    false
}

pub fn has_letter(t: &[u8]) -> bool {
    let Some(it) = num::cps(t) else { return true };
    for cp in it {
        if is_ltr_cp(cp) || is_rtl_cp(cp) {
            return true;
        }
        if (cp >= 0x0530 && cp <= 0x058F)
            || (cp >= 0x0900 && cp <= 0x10FF)
            || (cp >= 0x1200 && cp <= 0x137F)
            || (cp >= 0x1780 && cp <= 0x17FF)
            || (cp >= 0x1E00 && cp <= 0x1FFF)
            || cp >= 0x3040
        {
            return true;
        }
    }
    false
}

pub fn persian_digits(t: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let Some(it) = num::cps(t) else { return t.to_vec() };
    let mut changed = false;
    for cp in it {
        let mut c = cp;
        if cp >= 0x0660 && cp <= 0x0669 {
            c = cp - 0x0660 + 0x06F0;
            changed = true;
        }
        // (utf8Encode `catch 0`: nothing appended)
        let _ = num::push_cp(&mut out, c);
    }
    if changed { out } else { t.to_vec() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nfkc_table_is_sorted_and_whole() {
        assert_eq!(PFORMS_NFKC.len(), 731);
        for w in PFORMS_NFKC.windows(2) {
            assert!(w[0].0 < w[1].0);
        }
        assert_eq!(pform_of(0xFB50), Some("\u{671}"));
        assert_eq!(pform_of(0xFEFC), Some("\u{644}\u{627}"));
        assert_eq!(pform_of(0x0627), None);
    }

    #[test]
    fn presentation_forms_read_as_letters() {
        // lam-alef ligature and a final teh marbuta
        assert_eq!(arabic_logical("\u{FEFB}\u{FE94}".as_bytes()), "\u{644}\u{627}\u{629}".as_bytes());
        // a spacing shadda ligature: the marks alone
        assert_eq!(arabic_logical("\u{FC60}".as_bytes()), "\u{64E}\u{651}".as_bytes());
    }
}
