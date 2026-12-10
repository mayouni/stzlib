//! The LLAMA3 pre-tokenizer (tokenizer.ggml.pre = "lfm2", RADAR-LFM3-FAMILY-01): neural_gen.zig's `llama3PieceLen` at
//! stzlib 9f08c4dec, with the Unicode classes of clip_text.zig (`cpAt`, `isLetterCp`, `isNumberCp`, `isSpaceCp`) it
//! cuts by. The text is cut into pieces by the LLAMA3 pattern, alternative by alternative, in the pattern's order:
//!   (?:'[sS]|'[tT]|'[rR][eE]|'[vV][eE]|'[mM]|'[lL][lL]|'[dD])|[^\r\n\p{L}\p{N}]?\p{L}+|\p{N}{1,3}|
//!    ?[^\s\p{L}\p{N}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+
//!
//! Above ASCII, a letter is a codepoint of general category Lu, Ll, Lt, Lm or Lo and a number one of Nd, Nl or No, as
//! utf8proc's `utf8proc_category` answers them; the classes take that answer through `Classes`, since this library
//! does not build utf8proc yet (its build.rs builds it with part G). Below 128 the classes are ASCII's, as the Zig's.

/// The general-category questions the cut asks above ASCII (utf8proc_category's answer: letters 1 to 5, numbers 9 to
/// 11).
pub trait Classes {
    fn category(&self, cp: u32) -> i32;
}

/// clip_text.zig's `cpAt`: the codepoint at s[i] and its length; a byte that does not start a valid UTF-8 sequence there
/// is its own codepoint.
pub fn cp_at(s: &[u8], i: usize) -> (u32, usize) {
    let b = s[i];
    let n = match b {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => return (u32::from(b), 1),
    };
    if i + n > s.len() {
        return (u32::from(b), 1);
    }
    match std::str::from_utf8(&s[i..i + n]) {
        Ok(t) => (t.chars().next().map_or(u32::from(b), u32::from), n),
        Err(_) => (u32::from(b), 1),
    }
}

pub fn is_letter(c: &dyn Classes, cp: u32) -> bool {
    if cp < 128 {
        return (u32::from(b'a')..=u32::from(b'z')).contains(&cp) || (u32::from(b'A')..=u32::from(b'Z')).contains(&cp);
    }
    (1..=5).contains(&c.category(cp))
}

pub fn is_number(c: &dyn Classes, cp: u32) -> bool {
    if cp < 128 {
        return (u32::from(b'0')..=u32::from(b'9')).contains(&cp);
    }
    (9..=11).contains(&c.category(cp))
}

pub fn is_space(cp: u32) -> bool {
    matches!(cp, 0x20 | 0x09 | 0x0A | 0x0D | 0x0B | 0x0C | 0x85 | 0xA0 | 0x1680 | 0x2028 | 0x2029 | 0x202F | 0x205F | 0x3000)
        || (0x2000..=0x200A).contains(&cp)
}

fn is_nl(cp: u32) -> bool {
    cp == 0x0D || cp == 0x0A
}

/// The length in bytes of the piece the pattern matches at t[i..] (i < t.len()).
pub fn llama3_piece_len(c: &dyn Classes, t: &[u8], i: usize) -> usize {
    let (cp, c0len) = cp_at(t, i);
    // 1: a contraction
    if cp == u32::from(b'\'') && i + 1 < t.len() {
        let a = t[i + 1].to_ascii_lowercase();
        if matches!(a, b's' | b't' | b'm' | b'd') {
            return 2;
        }
        if i + 2 < t.len() {
            let b = t[i + 2].to_ascii_lowercase();
            if (a == b'r' && b == b'e') || (a == b'v' && b == b'e') || (a == b'l' && b == b'l') {
                return 3;
            }
        }
    }
    // 2: [^\r\n\p{L}\p{N}]? \p{L}+
    {
        let mut j = i;
        if !is_letter(c, cp) && !is_number(c, cp) && !is_nl(cp) && i + c0len < t.len() && is_letter(c, cp_at(t, i + c0len).0) {
            j = i + c0len;
        }
        if is_letter(c, cp_at(t, j).0) {
            while j < t.len() && is_letter(c, cp_at(t, j).0) {
                j += cp_at(t, j).1;
            }
            return j - i;
        }
    }
    // 3: \p{N}{1,3}
    if is_number(c, cp) {
        let mut j = i;
        let mut k = 0;
        while j < t.len() && k < 3 && is_number(c, cp_at(t, j).0) {
            j += cp_at(t, j).1;
            k += 1;
        }
        return j - i;
    }
    // 4: ' '? [^\s\p{L}\p{N}]+ [\r\n]*
    {
        let mut j = i;
        if cp == 0x20 {
            j += 1;
        }
        let st = j;
        while j < t.len() {
            let (x, xl) = cp_at(t, j);
            if is_space(x) || is_letter(c, x) || is_number(c, x) {
                break;
            }
            j += xl;
        }
        if j > st {
            while j < t.len() && (t[j] == b'\r' || t[j] == b'\n') {
                j += 1;
            }
            return j - i;
        }
    }
    if is_space(cp) {
        // the whitespace run, and where its last newline ends
        let mut w = i;
        let mut last_nl = 0;
        let mut last_len = 0;
        while w < t.len() {
            let (x, xl) = cp_at(t, w);
            if !is_space(x) {
                break;
            }
            if is_nl(x) {
                last_nl = w + xl;
            }
            last_len = xl;
            w += xl;
        }
        // 5: \s*[\r\n]+ -- up to the run's last newline
        if last_nl > i {
            return last_nl - i;
        }
        // 6: \s+(?!\S) -- all of it at the end of the text, else all but its last character
        if w == t.len() {
            return w - i;
        }
        if w - i > last_len {
            return w - i - last_len;
        }
        // 7: \s+
        return w - i;
    }
    // anything else (an unpaired byte): one codepoint
    c0len
}

/// The pieces `llama3Segment` cuts the text into, in order (each at least one byte).
pub fn llama3_pieces<'t>(c: &dyn Classes, text: &'t [u8]) -> Vec<&'t [u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let n = llama3_piece_len(c, text, i).max(1);
        let end = text.len().min(i + n);
        out.push(&text[i..end]);
        i += n;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for utf8proc in the tests: Lo for the CJK, Greek and Arabic letters used below, Nd for Arabic-Indic
    /// digits, Po (21) for everything else.
    struct Test;
    impl Classes for Test {
        fn category(&self, cp: u32) -> i32 {
            match cp {
                0x0391..=0x03C9 | 0x0627..=0x064A | 0x4E00..=0x9FFF => 5,
                0x0660..=0x0669 => 9,
                _ => 21,
            }
        }
    }

    fn cut(t: &str) -> Vec<String> {
        llama3_pieces(&Test, t.as_bytes()).iter().map(|p| String::from_utf8_lossy(p).into_owned()).collect()
    }

    #[test]
    fn the_pattern_alternative_by_alternative() {
        assert_eq!(cut("I'm here"), ["I", "'m", " here"]);
        assert_eq!(cut("they'll GO'RE"), ["they", "'ll", " GO", "'RE"]);
        assert_eq!(cut("12345 x"), ["123", "45", " x"]);
        assert_eq!(cut("hi!!\n\nok"), ["hi", "!!\n\n", "ok"]);
        assert_eq!(cut("a  b"), ["a", " ", " b"]);
        assert_eq!(cut("end   "), ["end", "   "]);
        assert_eq!(cut("x \n\n y"), ["x", " \n\n", " y"]);
        assert_eq!(cut("\u{3b1}\u{3b2} \u{4e2d}\u{6587}"), ["\u{3b1}\u{3b2}", " \u{4e2d}\u{6587}"]);
        assert_eq!(cut("\u{661}\u{662}\u{663}\u{664}"), ["\u{661}\u{662}\u{663}", "\u{664}"]);
        assert_eq!(cut("$x"), ["$x"]);
        assert_eq!(cut(" ..."), [" ..."]);
    }

    #[test]
    fn bytes_that_are_not_utf8_are_their_own_codepoints() {
        assert_eq!(cp_at(&[0xC3, 0xA9], 0), (0xE9, 2));
        assert_eq!(cp_at(&[0xC3], 0), (0xC3, 1));
        assert_eq!(cp_at(&[0xC0, 0x80], 0), (0xC0, 1));
        assert_eq!(cp_at(&[0xED, 0xA0, 0x80], 0), (0xED, 1));
        assert_eq!(cp_at(&[0x80], 0), (0x80, 1));
        assert_eq!(llama3_pieces(&Test, &[0xFF, 0xFE]).len(), 1);
    }
}
