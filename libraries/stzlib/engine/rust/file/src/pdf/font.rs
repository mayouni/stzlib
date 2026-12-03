//! Fonts and their encodings, ported from the "Fonts" part of pdf.zig at stzlib 9f08c4dec (lines 765-1148): the
//! WinAnsi and MacRoman high halves, the glyph names a /Differences array uses, the methods of `Font` (the struct is
//! model::Font), the text conversions, the ToUnicode parser and loadFont.
//!
//! Differences from the Zig, in the group's report: none in behaviour. Where the Zig's arithmetic overflows (a code
//! counted past 2^32 - 1 in a ToUnicode range, a /W range or a /Differences array), the Rust stops the call with a
//! panic, as the Zig's ReleaseSafe build stops the host; the seam turns the panic into a refusal.

use std::rc::Rc;

use super::doc::{eq, num_of, Doc};
use super::model::{Font, PdfError};
use super::num;
use super::std14;
use super::syntax::{hex_val, Dict, Obj, Parser};

/// WinAnsiEncoding's codes 128 to 159 (0xFFFD: no character).
pub const WIN_HI: [u32; 32] = [
    0x20AC, 0xFFFD, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0xFFFD, 0x017D,
    0xFFFD, 0xFFFD, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0xFFFD,
    0x017E, 0x0178,
];

/// MacRomanEncoding's codes 128 to 255.
pub const MAC_HI: [u32; 128] = [
    0x00C4, 0x00C5, 0x00C7, 0x00C9, 0x00D1, 0x00D6, 0x00DC, 0x00E1, 0x00E0, 0x00E2, 0x00E4, 0x00E3, 0x00E5, 0x00E7, 0x00E9, 0x00E8,
    0x00EA, 0x00EB, 0x00ED, 0x00EC, 0x00EE, 0x00EF, 0x00F1, 0x00F3, 0x00F2, 0x00F4, 0x00F6, 0x00F5, 0x00FA, 0x00F9, 0x00FB, 0x00FC,
    0x2020, 0x00B0, 0x00A2, 0x00A3, 0x00A7, 0x2022, 0x00B6, 0x00DF, 0x00AE, 0x00A9, 0x2122, 0x00B4, 0x00A8, 0x2260, 0x00C6, 0x00D8,
    0x221E, 0x00B1, 0x2264, 0x2265, 0x00A5, 0x00B5, 0x2202, 0x2211, 0x220F, 0x03C0, 0x222B, 0x00AA, 0x00BA, 0x03A9, 0x00E6, 0x00F8,
    0x00BF, 0x00A1, 0x00AC, 0x221A, 0x0192, 0x2248, 0x2206, 0x00AB, 0x00BB, 0x2026, 0x00A0, 0x00C0, 0x00C3, 0x00D5, 0x0152, 0x0153,
    0x2013, 0x2014, 0x201C, 0x201D, 0x2018, 0x2019, 0x00F7, 0x25CA, 0x00FF, 0x0178, 0x2044, 0x20AC, 0x2039, 0x203A, 0xFB01, 0xFB02,
    0x2021, 0x00B7, 0x201A, 0x201E, 0x2030, 0x00C2, 0x00CA, 0x00C1, 0x00CB, 0x00C8, 0x00CD, 0x00CE, 0x00CF, 0x00CC, 0x00D3, 0x00D4,
    0xF8FF, 0x00D2, 0x00DA, 0x00DB, 0x00D9, 0x0131, 0x02C6, 0x02DC, 0x00AF, 0x02D8, 0x02D9, 0x02DA, 0x00B8, 0x02DD, 0x02DB, 0x02C7,
];

/// A glyph name and its code point.
pub struct GlyphName {
    pub n: &'static [u8],
    pub c: u32,
}

/// The glyph names a /Differences array uses, beyond a single letter and the uniXXXX / uXXXX[XX] forms.
pub static GLYPH_NAMES: &[GlyphName] = &[
    GlyphName { n: b"space", c: 0x20 },
    GlyphName { n: b"exclam", c: 0x21 },
    GlyphName { n: b"quotedbl", c: 0x22 },
    GlyphName { n: b"numbersign", c: 0x23 },
    GlyphName { n: b"dollar", c: 0x24 },
    GlyphName { n: b"percent", c: 0x25 },
    GlyphName { n: b"ampersand", c: 0x26 },
    GlyphName { n: b"quotesingle", c: 0x27 },
    GlyphName { n: b"parenleft", c: 0x28 },
    GlyphName { n: b"parenright", c: 0x29 },
    GlyphName { n: b"asterisk", c: 0x2A },
    GlyphName { n: b"plus", c: 0x2B },
    GlyphName { n: b"comma", c: 0x2C },
    GlyphName { n: b"hyphen", c: 0x2D },
    GlyphName { n: b"period", c: 0x2E },
    GlyphName { n: b"slash", c: 0x2F },
    GlyphName { n: b"zero", c: 0x30 },
    GlyphName { n: b"one", c: 0x31 },
    GlyphName { n: b"two", c: 0x32 },
    GlyphName { n: b"three", c: 0x33 },
    GlyphName { n: b"four", c: 0x34 },
    GlyphName { n: b"five", c: 0x35 },
    GlyphName { n: b"six", c: 0x36 },
    GlyphName { n: b"seven", c: 0x37 },
    GlyphName { n: b"eight", c: 0x38 },
    GlyphName { n: b"nine", c: 0x39 },
    GlyphName { n: b"colon", c: 0x3A },
    GlyphName { n: b"semicolon", c: 0x3B },
    GlyphName { n: b"less", c: 0x3C },
    GlyphName { n: b"equal", c: 0x3D },
    GlyphName { n: b"greater", c: 0x3E },
    GlyphName { n: b"question", c: 0x3F },
    GlyphName { n: b"at", c: 0x40 },
    GlyphName { n: b"bracketleft", c: 0x5B },
    GlyphName { n: b"backslash", c: 0x5C },
    GlyphName { n: b"bracketright", c: 0x5D },
    GlyphName { n: b"asciicircum", c: 0x5E },
    GlyphName { n: b"underscore", c: 0x5F },
    GlyphName { n: b"grave", c: 0x60 },
    GlyphName { n: b"braceleft", c: 0x7B },
    GlyphName { n: b"bar", c: 0x7C },
    GlyphName { n: b"braceright", c: 0x7D },
    GlyphName { n: b"asciitilde", c: 0x7E },
    GlyphName { n: b"quoteleft", c: 0x2018 },
    GlyphName { n: b"quoteright", c: 0x2019 },
    GlyphName { n: b"quotedblleft", c: 0x201C },
    GlyphName { n: b"quotedblright", c: 0x201D },
    GlyphName { n: b"quotesinglbase", c: 0x201A },
    GlyphName { n: b"quotedblbase", c: 0x201E },
    GlyphName { n: b"endash", c: 0x2013 },
    GlyphName { n: b"emdash", c: 0x2014 },
    GlyphName { n: b"bullet", c: 0x2022 },
    GlyphName { n: b"ellipsis", c: 0x2026 },
    GlyphName { n: b"fi", c: 0xFB01 },
    GlyphName { n: b"fl", c: 0xFB02 },
    GlyphName { n: b"ff", c: 0xFB00 },
    GlyphName { n: b"ffi", c: 0xFB03 },
    GlyphName { n: b"ffl", c: 0xFB04 },
    GlyphName { n: b"Euro", c: 0x20AC },
    GlyphName { n: b"trademark", c: 0x2122 },
    GlyphName { n: b"copyright", c: 0xA9 },
    GlyphName { n: b"registered", c: 0xAE },
    GlyphName { n: b"degree", c: 0xB0 },
    GlyphName { n: b"section", c: 0xA7 },
    GlyphName { n: b"paragraph", c: 0xB6 },
    GlyphName { n: b"dagger", c: 0x2020 },
    GlyphName { n: b"daggerdbl", c: 0x2021 },
    GlyphName { n: b"guillemotleft", c: 0xAB },
    GlyphName { n: b"guillemotright", c: 0xBB },
    GlyphName { n: b"guilsinglleft", c: 0x2039 },
    GlyphName { n: b"guilsinglright", c: 0x203A },
    GlyphName { n: b"periodcentered", c: 0xB7 },
    GlyphName { n: b"minus", c: 0x2212 },
    GlyphName { n: b"multiply", c: 0xD7 },
    GlyphName { n: b"divide", c: 0xF7 },
    GlyphName { n: b"plusminus", c: 0xB1 },
    GlyphName { n: b"germandbls", c: 0xDF },
    GlyphName { n: b"AE", c: 0xC6 },
    GlyphName { n: b"ae", c: 0xE6 },
    GlyphName { n: b"OE", c: 0x152 },
    GlyphName { n: b"oe", c: 0x153 },
    GlyphName { n: b"Oslash", c: 0xD8 },
    GlyphName { n: b"oslash", c: 0xF8 },
    GlyphName { n: b"dotlessi", c: 0x131 },
    GlyphName { n: b"nbspace", c: 0xA0 },
    GlyphName { n: b"sterling", c: 0xA3 },
    GlyphName { n: b"yen", c: 0xA5 },
    GlyphName { n: b"cent", c: 0xA2 },
    GlyphName { n: b"exclamdown", c: 0xA1 },
    GlyphName { n: b"questiondown", c: 0xBF },
    GlyphName { n: b"ordfeminine", c: 0xAA },
    GlyphName { n: b"ordmasculine", c: 0xBA },
    GlyphName { n: b"mu", c: 0xB5 },
    GlyphName { n: b"Eth", c: 0xD0 },
    GlyphName { n: b"eth", c: 0xF0 },
    GlyphName { n: b"Thorn", c: 0xDE },
    GlyphName { n: b"thorn", c: 0xFE },
    GlyphName { n: b"onehalf", c: 0xBD },
    GlyphName { n: b"onequarter", c: 0xBC },
    GlyphName { n: b"threequarters", c: 0xBE },
    GlyphName { n: b"brokenbar", c: 0xA6 },
    GlyphName { n: b"logicalnot", c: 0xAC },
    GlyphName { n: b"dieresis", c: 0xA8 },
    GlyphName { n: b"acute", c: 0xB4 },
    GlyphName { n: b"cedilla", c: 0xB8 },
    GlyphName { n: b"macron", c: 0xAF },
    GlyphName { n: b"circumflex", c: 0x2C6 },
    GlyphName { n: b"tilde", c: 0x2DC },
];

/// A letter with an accent named after it ("eacute", "Ccedilla") composes to its precomposed Latin-1 code point.
pub struct Accent {
    pub suffix: &'static [u8],
    pub base: &'static [u8],
    pub cps: &'static [u32],
}

pub static ACCENTS: &[Accent] = &[
    Accent { suffix: b"grave", base: b"AEIOUaeiou", cps: &[0xC0, 0xC8, 0xCC, 0xD2, 0xD9, 0xE0, 0xE8, 0xEC, 0xF2, 0xF9] },
    Accent {
        suffix: b"acute",
        base: b"AEIOUYaeiouy",
        cps: &[0xC1, 0xC9, 0xCD, 0xD3, 0xDA, 0xDD, 0xE1, 0xE9, 0xED, 0xF3, 0xFA, 0xFD],
    },
    Accent { suffix: b"circumflex", base: b"AEIOUaeiou", cps: &[0xC2, 0xCA, 0xCE, 0xD4, 0xDB, 0xE2, 0xEA, 0xEE, 0xF4, 0xFB] },
    Accent {
        suffix: b"dieresis",
        base: b"AEIOUaeiouy",
        cps: &[0xC4, 0xCB, 0xCF, 0xD6, 0xDC, 0xE4, 0xEB, 0xEF, 0xF6, 0xFC, 0xFF],
    },
    Accent { suffix: b"tilde", base: b"ANOano", cps: &[0xC3, 0xD1, 0xD5, 0xE3, 0xF1, 0xF5] },
    Accent { suffix: b"ring", base: b"Aa", cps: &[0xC5, 0xE5] },
    Accent { suffix: b"cedilla", base: b"Cc", cps: &[0xC7, 0xE7] },
    Accent { suffix: b"caron", base: b"SZsz", cps: &[0x160, 0x17D, 0x161, 0x17E] },
];

/// std.fmt.parseInt(u21, t, 16) as the Zig's standard library has it: an optional sign first ('+'; or '-', which an
/// unsigned type takes only before digits that are all zero), underscores between digits, hex digits of either case,
/// and a value past u21 refused.
fn parse_u21_hex(t: &[u8]) -> Option<u32> {
    if t.is_empty() {
        return None;
    }
    let (neg, digits) = match t[0] {
        b'+' => (false, &t[1..]),
        b'-' => (true, &t[1..]),
        _ => (false, t),
    };
    if digits.is_empty() {
        return None;
    }
    if digits[0] == b'_' || digits[digits.len() - 1] == b'_' {
        return None;
    }
    let mut acc: u32 = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        let dg = u32::from(hex_val(c)?);
        if neg {
            // (a negative unsigned number: only a zero fits)
            if dg != 0 {
                return None;
            }
            continue;
        }
        acc = acc * 16 + dg;
        if acc > 0x1F_FFFF {
            return None;
        }
    }
    Some(acc)
}

/// The code point a glyph name stands for: a single letter, uniXXXX, uXXXX[XX], a named glyph, or a Latin letter
/// with its accent named after it; None for any other name. A suffix after a point ("a.sc") is dropped first.
pub fn glyph_codepoint(name_in: &[u8]) -> Option<u32> {
    let mut name = name_in;
    if let Some(k) = name.iter().position(|&c| c == b'.') {
        name = &name[..k];
    }
    if name.is_empty() {
        return None;
    }
    if name.len() == 1 && name[0].is_ascii_alphabetic() {
        return Some(u32::from(name[0]));
    }
    if name.len() == 7 && name.starts_with(b"uni") {
        return parse_u21_hex(&name[3..7]);
    }
    if name.len() >= 5 && name.len() <= 7 && name[0] == b'u' {
        return parse_u21_hex(&name[1..]);
    }
    for g in GLYPH_NAMES {
        if eq(g.n, name) {
            return Some(g.c);
        }
    }
    if name.len() >= 2 {
        for ac in ACCENTS {
            if name.len() == 1 + ac.suffix.len() && name.ends_with(ac.suffix) {
                if let Some(k) = ac.base.iter().position(|&b| b == name[0]) {
                    return Some(ac.cps[k]);
                }
            }
        }
    }
    None
}

impl Font {
    /// The text of a code: the ToUnicode map's, else a simple font's encoding's; empty when neither names it.
    pub fn text(&self, code: u32) -> &[u8] {
        if let Some(t) = self.cmap.get(&code) {
            return t;
        }
        if !self.two_byte && code < 256 {
            if let Some(Some(t)) = usize::try_from(code).ok().and_then(|i| self.enc.get(i)) {
                return t;
            }
        }
        &[]
    }

    /// The width of a code, in glyph units (thousandths, or a Type3 font's own units).
    pub fn width(&self, code: u32) -> f32 {
        if let Some(w) = self.widths.get(&code) {
            return *w;
        }
        // a standard font the file names without widths: the glyph's text, through the font's encoding, finds its
        // published width (every glyph used to take the 500 default, so a line of Helvetica ran a fifth too long)
        if let Some(t) = self.std14w {
            let s = self.text(code);
            if !s.is_empty() {
                let n = num::seq_len(s[0]).unwrap_or(1);
                if n <= s.len() {
                    let cp = num::decode1(&s[..n]).unwrap_or(0);
                    if let Some(w) = std14::width_of(t, cp) {
                        return w;
                    }
                }
            }
        }
        self.dw
    }
}

/// The UTF-8 of one code point; empty for one that is no character.
pub fn utf8_of(cp: u32) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    if !num::push_cp(&mut out, cp) {
        return Vec::new();
    }
    out
}

/// Latin-1 (PDFDocEncoding above 0x9F) to UTF-8.
pub fn latin1_to_utf8(b: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    for &c in b {
        if c < 0x80 {
            out.push(c);
            continue;
        }
        // (every byte is a character: nothing is refused)
        let _ = num::push_cp(&mut out, u32::from(c));
    }
    out
}

/// UTF-16BE to UTF-8: a surrogate pair joined; a lone surrogate, which is no character, dropped; an odd last byte
/// ignored.
pub fn utf16be_to_utf8(b: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut i: usize = 0;
    while i + 1 < b.len() {
        let mut cp: u32 = (u32::from(b[i]) << 8) | u32::from(b[i + 1]);
        if (0xD800..=0xDBFF).contains(&cp) && i + 3 < b.len() {
            let lo: u32 = (u32::from(b[i + 2]) << 8) | u32::from(b[i + 3]);
            if (0xDC00..=0xDFFF).contains(&lo) {
                cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                i += 2;
            }
        }
        // (a code point utf8Encode refuses is skipped: the Zig's `catch continue`, whose continue still steps i)
        let _ = num::push_cp(&mut out, cp);
        i += 2;
    }
    out
}

/// A code's bytes read as one big-endian number (the high bytes of a code longer than four are shifted out).
pub fn code_of(b: &[u8]) -> u32 {
    let mut v: u32 = 0;
    for &c in b {
        v = (v << 8) | u32::from(c);
    }
    v
}

/// Where parseToUnicode is: between which begin/end pair.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    None,
    Cs,
    BfChar,
    BfRange,
}

/// ToUnicode: codespace ranges set the code width; bfchar and bfrange (both forms) map codes to UTF-16BE text.
pub fn parse_to_unicode(f: &mut Font, data: &[u8]) {
    let mut p = Parser::new(Rc::from(data), 0, None);
    let mut ops: Vec<Obj> = Vec::new();
    let mut mode = Mode::None;
    loop {
        let o = match p.parse() {
            Ok(o) => o,
            Err(PdfError::Eof) => break,
            Err(_) => continue,
        };
        if let Obj::Op(t) = &o {
            let t: &[u8] = t;
            if eq(t, b"begincodespacerange") {
                mode = Mode::Cs;
            } else if eq(t, b"beginbfchar") {
                mode = Mode::BfChar;
            } else if eq(t, b"beginbfrange") {
                mode = Mode::BfRange;
            } else if eq(t, b"endcodespacerange") {
                let mut k: usize = 0;
                while k + 1 < ops.len() {
                    if let Obj::Str(s) = &ops[k] {
                        f.two_byte = s.len() >= 2;
                    }
                    k += 2;
                }
                mode = Mode::None;
            } else if eq(t, b"endbfchar") {
                let mut k: usize = 0;
                while k + 1 < ops.len() {
                    if let (Obj::Str(src), Obj::Str(dst)) = (&ops[k], &ops[k + 1]) {
                        f.cmap.insert(code_of(src), utf16be_to_utf8(dst));
                    }
                    k += 2;
                }
                mode = Mode::None;
            } else if eq(t, b"endbfrange") {
                let mut k: usize = 0;
                while k + 2 < ops.len() {
                    let range = match (&ops[k], &ops[k + 1]) {
                        (Obj::Str(a), Obj::Str(b)) => Some((code_of(a), code_of(b))),
                        _ => None,
                    };
                    if let Some((lo, hi)) = range {
                        if !(hi < lo || hi - lo > 65535) {
                            match &ops[k + 2] {
                                Obj::Str(dst) => {
                                    let mut c = lo;
                                    let mut cur: Vec<u8> = dst.to_vec();
                                    while c <= hi {
                                        f.cmap.insert(c, utf16be_to_utf8(&cur));
                                        let mut nxt = cur.clone();
                                        // (the destination counts up as a whole number: a range may run across a byte
                                        //  boundary, <0249> <027b> <3131> and MuPDF's whole-font maps do)
                                        let mut bi = nxt.len();
                                        while bi > 0 {
                                            bi -= 1;
                                            nxt[bi] = nxt[bi].wrapping_add(1);
                                            if nxt[bi] != 0 || nxt.len() - bi >= 2 {
                                                break;
                                            }
                                        }
                                        cur = nxt;
                                        // (a range that ends at the last u32 code overflows here: the Zig stops too)
                                        c = c.checked_add(1).expect("pdf: a ToUnicode range past the last code");
                                    }
                                }
                                Obj::Arr(arr) => {
                                    for (j, x) in arr.iter().enumerate() {
                                        let Obj::Str(xs) = x else { continue };
                                        let jj = u32::try_from(j).expect("pdf: a ToUnicode array index");
                                        let code = lo.checked_add(jj).expect("pdf: a ToUnicode code past the last one");
                                        f.cmap.insert(code, utf16be_to_utf8(xs));
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    k += 3;
                }
                mode = Mode::None;
            }
            ops.clear();
            continue;
        }
        if mode != Mode::None {
            ops.push(o);
        }
    }
}

/// A font name without its subset tag: "AAAAAA+FranklinGothic-Book" -> "FranklinGothic-Book"
pub fn face_base(n: &[u8]) -> &[u8] {
    if n.len() > 7 && n[6] == b'+' {
        return &n[7..];
    }
    n
}

/// The base encoding of a simple font. (The Zig names a third, standard, that it never chooses.)
#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum BaseEnc {
    Win,
    Mac,
    Std,
}

/// The text `t` holds `s`.
fn has(t: &[u8], s: &[u8]) -> bool {
    num::index_of(t, s).is_some()
}

/// A font dictionary read: its codes' text (ToUnicode, else its encoding), its widths, its style.
pub fn load_font(d: &mut Doc, fd: &Rc<Dict>) -> Result<Font, PdfError> {
    let mut f = Font::default();
    let sub = d.get(fd, b"Subtype");
    let is0 = sub.is_name(b"Type0");
    let bf = d.get(fd, b"BaseFont");
    let mut base_name: &[u8] = bf.as_name().unwrap_or_default();
    if let Some(k) = base_name.iter().position(|&c| c == b'+') {
        base_name = &base_name[k + 1..];
    }
    let mut desc: Option<Rc<Dict>> = d.dict_of(&fd.get(b"FontDescriptor").unwrap_or(Obj::Nul));
    if is0 {
        f.two_byte = true;
        f.dw = 1000.0;
        let dfs = d.get(fd, b"DescendantFonts");
        if let Obj::Arr(dfa) = &dfs {
            if !dfa.is_empty() {
                if let Some(cid) = d.dict_of(&dfa[0]) {
                    if let Some(v) = num_of(&d.get(&cid, b"DW")) {
                        f.dw = num::f32_of(v);
                    }
                    if desc.is_none() {
                        desc = d.dict_of(&cid.get(b"FontDescriptor").unwrap_or(Obj::Nul));
                    }
                    let w = d.get(&cid, b"W");
                    if let Obj::Arr(items) = &w {
                        let mut k: usize = 0;
                        while k < items.len() {
                            let Some(c0) = num_of(&d.resolve(&items[k])) else { break };
                            if k + 1 >= items.len() {
                                break;
                            }
                            let nx = d.resolve(&items[k + 1]);
                            if let Obj::Arr(nxa) = &nx {
                                for (j, wv) in nxa.iter().enumerate() {
                                    if let Some(v) = num_of(&d.resolve(wv)) {
                                        let jj = u32::try_from(j).expect("pdf: a /W array index");
                                        let code = num::u32_of(c0).checked_add(jj).expect("pdf: a /W code past the last one");
                                        f.widths.insert(code, num::f32_of(v));
                                    }
                                }
                                k += 2;
                            } else {
                                if k + 2 >= items.len() {
                                    break;
                                }
                                let Some(c1) = num_of(&nx) else { break };
                                let Some(v) = num_of(&d.resolve(&items[k + 2])) else { break };
                                let mut c: u32 = num::u32_of(c0);
                                while c <= num::u32_of(c1) && c - num::u32_of(c0) < 65536 {
                                    f.widths.insert(c, num::f32_of(v));
                                    // (a range that ends at the last u32 code overflows here: the Zig stops too)
                                    c = c.checked_add(1).expect("pdf: a /W range past the last code");
                                }
                                k += 3;
                            }
                        }
                    }
                }
            }
        }
    } else {
        // simple font: base encoding, then /Differences
        let mut base_enc = BaseEnc::Win;
        let enc = d.get(fd, b"Encoding");
        let mut diffs: Option<Rc<[Obj]>> = None;
        match &enc {
            Obj::Name(nm) => {
                if eq(nm, b"MacRomanEncoding") {
                    base_enc = BaseEnc::Mac;
                }
            }
            Obj::Dict(ed) => {
                let be = d.get(ed, b"BaseEncoding");
                if be.is_name(b"MacRomanEncoding") {
                    base_enc = BaseEnc::Mac;
                }
                let df = d.get(ed, b"Differences");
                if let Obj::Arr(dfa) = df {
                    diffs = Some(dfa);
                }
            }
            _ => {}
        }
        for c in 0..256usize {
            let mut cp: u32 = u32::try_from(c).expect("pdf: a code below 256");
            if c < 32 {
                continue;
            }
            if c >= 128 {
                if base_enc == BaseEnc::Mac {
                    cp = MAC_HI[c - 128];
                } else if c < 160 {
                    cp = WIN_HI[c - 128];
                }
            }
            // (WinAnsiEncoding sends its unused codes to the bullet: ReportLab draws a list bullet as the byte 127)
            if base_enc != BaseEnc::Mac && (c == 0x7F || c == 0x81 || c == 0x8D || c == 0x8F || c == 0x90 || c == 0x9D) {
                cp = 0x2022;
            }
            if cp == 0xFFFD {
                continue;
            }
            f.enc[c] = Some(utf8_of(cp));
        }
        if let Some(arr) = &diffs {
            let mut code: u32 = 0;
            for x in arr.iter() {
                let xr = d.resolve(x);
                match &xr {
                    Obj::Num(v) => code = num::u32_of(*v),
                    Obj::Name(nm) => {
                        if code < 256 {
                            if let Some(cp) = glyph_codepoint(nm) {
                                let ci = usize::try_from(code).expect("pdf: a code below 256");
                                f.enc[ci] = Some(utf8_of(cp));
                            }
                        }
                        code = code.checked_add(1).expect("pdf: a /Differences code past the last one");
                    }
                    _ => {}
                }
            }
        }
        let fc = num_of(&d.get(fd, b"FirstChar")).unwrap_or(0.0);
        let ws = d.get(fd, b"Widths");
        if let Obj::Arr(wsa) = &ws {
            for (j, wv) in wsa.iter().enumerate() {
                if let Some(v) = num_of(&d.resolve(wv)) {
                    let jj = u32::try_from(j).expect("pdf: a /Widths index");
                    let code = num::u32_of(fc).checked_add(jj).expect("pdf: a /Widths code past the last one");
                    f.widths.insert(code, num::f32_of(v));
                }
            }
        }
    }
    if let Some(dd) = &desc {
        if let Some(v) = num_of(&d.get(dd, b"MissingWidth")) {
            if !is0 && v > 0.0 {
                f.dw = num::f32_of(v);
            }
        }
        if let Some(fl) = num_of(&d.get(dd, b"Flags")) {
            let flags: u32 = num::u32_of(fl);
            if flags & 1 != 0 {
                f.mono = true;
            }
            if flags & 0x40000 != 0 {
                f.bold = true;
            }
            if flags & 0x40 != 0 {
                f.italic = true;
            }
        }
        if let Some(v) = num_of(&d.get(dd, b"FontWeight")) {
            if v >= 600.0 {
                f.bold = true;
            }
        }
    }
    let ln = base_name.len().min(128);
    let lower: Vec<u8> = base_name[..ln].to_ascii_lowercase();
    // ("FranklinGothic-Demi" is a semibold)
    if has(&lower, b"bold") || has(&lower, b"black") || has(&lower, b"heavy") || has(&lower, b"semibold") || has(&lower, b"demi")
    {
        f.bold = true;
    }
    if has(&lower, b"italic") || has(&lower, b"oblique") {
        f.italic = true;
    }
    if has(&lower, b"mono") || has(&lower, b"courier") || has(&lower, b"consol") || has(&lower, b"menlo") {
        f.mono = true;
    }
    // a Type3 font gives its widths in glyph units, turned into text space by its own FontMatrix (Chrome draws
    // synthetic bold this way): read as thousandths, every advance would be wrong
    if sub.is_name(b"Type3") {
        let fm = d.get(fd, b"FontMatrix");
        if let Obj::Arr(fma) = &fm {
            if !fma.is_empty() {
                if let Some(v) = num_of(&d.resolve(&fma[0])) {
                    if v != 0.0 {
                        f.wscale = num::f32_of(v.abs());
                    }
                }
            }
        }
        // (a Type3 font whose descriptor names a real, upright face may be that face emboldened by the browser --
        //  the descriptor still says weight 400, the outlines are drawn thicker; whether it is, the page's other
        //  fonts tell: see font_for)
        if let Some(dd) = &desc {
            let fnm = d.get(dd, b"FontName");
            let upright = num_of(&d.get(dd, b"ItalicAngle")).unwrap_or(0.0) == 0.0;
            if let Obj::Name(fname) = &fnm {
                if upright {
                    f.t3_face = face_base(fname).to_vec();
                }
            }
        }
    }
    // one of the twelve Latin standard fonts, named without a /Widths array: every reader is expected to know its
    // widths (PDF 1.7, 9.6.2.2), so they are taken from Adobe's published metrics (std14.rs)
    if !f.two_byte && f.widths.is_empty() && !sub.is_name(b"Type3") {
        f.std14w = std14::table(base_name);
    }
    let tu = d.resolve(&fd.get(b"ToUnicode").unwrap_or(Obj::Nul));
    if let Obj::Stream(st) = &tu {
        if let Ok(data) = d.decode(st) {
            let tb = f.two_byte;
            parse_to_unicode(&mut f, &data);
            // (a simple font's codes are one byte whatever its ToUnicode codespace says: matplotlib writes <0000> <ffff>)
            f.two_byte = if is0 { tb || f.two_byte } else { tb };
        }
    }
    Ok(f)
}
