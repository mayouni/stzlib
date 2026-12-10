//! Part A of STRING-SPLIT-01: ASCII case helpers, ported from `engine/src/ascii.zig` at stzlib 9f08c4dec. Only the
//! letters A-Z and a-z change; every other byte, the bytes 128-255 included, is left as it is.

pub fn lower(b: u8) -> u8 {
    if b.is_ascii_uppercase() { b | 0x20 } else { b }
}

pub fn upper(b: u8) -> u8 {
    if b.is_ascii_lowercase() { b & 0xDF } else { b }
}

/// True when `a`, lowered, equals `b_lower` (which is already lower case).
pub fn eql_ignore_case(a: &[u8], b_lower: &[u8]) -> bool {
    a.len() == b_lower.len() && a.iter().zip(b_lower).all(|(&x, &y)| lower(x) == y)
}

/// Writes `src` into `dst` with its ASCII letters in upper (or lower) case; `dst` is at least as long as `src`.
pub fn case_into(src: &[u8], dst: &mut [u8], to_upper: bool) {
    for (d, &b) in dst.iter_mut().zip(src) {
        *d = if to_upper { upper(b) } else { lower(b) };
    }
}
