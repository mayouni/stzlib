//! Part A of STRING-SPLIT-01: the six char names of the string group, ported from `engine/src/char.zig` and their
//! bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec.
//!
//! A codepoint crosses as a u32 (the bridge's @intFromFloat into u32). One difference: the four tests take the
//! codepoint as an i32 (`@intCast`), and a codepoint past 2^31 - 1 stops the Zig host there; here it is refused.

use crate::unicode;

fn as_i32(cp: u32) -> i32 {
    i32::try_from(cp).expect("a codepoint past 2^31 - 1")
}

/// The codepoint of the text's first character; 0 for the empty text or a first character that is not valid UTF-8.
pub fn char_unicode(s: &[u8]) -> u32 {
    let Some(&first) = s.first() else { return 0 };
    let Some(n) = crate::core::utf8_seq_len(first) else { return 0 };
    if s.len() < n {
        return 0;
    }
    crate::core::utf8_decode(&s[..n]).unwrap_or(0)
}

/// The UTF-8 bytes of a codepoint; the empty text for a surrogate or a value past U+10FFFF.
pub fn char_to_utf8(cp: u32) -> Vec<u8> {
    match char::from_u32(cp) {
        Some(c) => {
            let mut buf = [0u8; 4];
            c.encode_utf8(&mut buf).as_bytes().to_vec()
        }
        None => Vec::new(),
    }
}

pub fn char_is_letter(cp: u32) -> i32 {
    unicode::is_letter(as_i32(cp))
}

pub fn char_is_digit(cp: u32) -> i32 {
    unicode::is_digit(as_i32(cp))
}

pub fn char_is_upper(cp: u32) -> i32 {
    unicode::is_upper(as_i32(cp))
}

pub fn char_is_lower(cp: u32) -> i32 {
    unicode::is_lower(as_i32(cp))
}
