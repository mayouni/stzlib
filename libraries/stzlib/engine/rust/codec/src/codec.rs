//! Text codecs on bytes: Base64 (the standard alphabet, with padding), hexadecimal, URL percent-encoding, ROT13.
//!
//! Ported from `engine/src/codec.zig` at stzlib 9f08c4dec, function for function. An input a decoder cannot read
//! answers an empty text, as the Zig bridge answers every error code it receives (-1, -2) as an empty text.
//!
//! Two differences from the Zig column, each recorded in the group's report:
//!
//! * an answer is whole, whatever its length. The Zig bridge writes into a fixed buffer of 65,536 bytes: an answer
//!   longer than that is answered empty (encode, decode, URL encode and decode), or cut at 65,536 bytes (ROT13);
//! * Base64 decoding answers the decoded bytes, no more. `codec_base64_decode` answers `calcSizeUpperBound` bytes,
//!   three for every four characters, so a text that ends in one or two `=` is answered with one or two bytes more
//!   than it holds, bytes the decoder never wrote.
//!
//! The Base64 decoder reads as Zig's `std.base64.standard.Decoder` reads: a length that is a multiple of 4, the
//! standard alphabet, `=` only at the end and only as many as the last group needs, and no bits set past the last
//! byte (so "QR==" is refused where "QQ==" is "A").

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const PAD: u8 = b'=';

/// The low eight bits of `x`.
fn low_byte(x: u32) -> u8 {
    x.to_le_bytes()[0]
}

/// The Base64 character of the low six bits of `x`.
fn base64_char(x: u32) -> u8 {
    BASE64[usize::from(low_byte(x) & 0x3f)]
}

pub fn base64_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len().div_ceil(3) * 4);
    let mut groups = data.chunks_exact(3);
    for g in &mut groups {
        let n = (u32::from(g[0]) << 16) | (u32::from(g[1]) << 8) | u32::from(g[2]);
        out.extend_from_slice(&[base64_char(n >> 18), base64_char(n >> 12), base64_char(n >> 6), base64_char(n)]);
    }
    match *groups.remainder() {
        [a] => {
            let n = u32::from(a) << 16;
            out.extend_from_slice(&[base64_char(n >> 18), base64_char(n >> 12), PAD, PAD]);
        }
        [a, b] => {
            let n = (u32::from(a) << 16) | (u32::from(b) << 8);
            out.extend_from_slice(&[base64_char(n >> 18), base64_char(n >> 12), base64_char(n >> 6), PAD]);
        }
        _ => {}
    }
    out
}

/// The value of a Base64 character, or None for a character outside the alphabet (`=` included).
fn base64_value(ch: u8) -> Option<u32> {
    BASE64.iter().position(|&c| c == ch).and_then(|i| u32::try_from(i).ok())
}

/// The decoded bytes, or None where Zig's decoder answers an error.
fn base64_decode_strict(data: &[u8]) -> Option<Vec<u8>> {
    if data.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(data.len() / 4 * 3);
    // Zig's accumulator is a u12: the bits shifted past its twelfth are dropped
    let mut acc: u32 = 0;
    let mut acc_len: u32 = 0;
    let mut leftover: Option<usize> = None;
    for (i, &ch) in data.iter().enumerate() {
        let Some(d) = base64_value(ch) else {
            if ch != PAD {
                return None;
            }
            leftover = Some(i);
            break;
        };
        acc = ((acc << 6) & 0xfff) | d;
        acc_len += 6;
        if acc_len >= 8 {
            acc_len -= 8;
            out.push(low_byte(acc >> acc_len));
        }
    }
    if acc_len > 4 || (acc & ((1 << acc_len) - 1)) != 0 {
        return None;
    }
    if let Some(start) = leftover {
        let padding_len = acc_len / 2;
        let mut padding_chars: u32 = 0;
        for &ch in &data[start..] {
            if ch != PAD {
                return None;
            }
            padding_chars += 1;
        }
        if padding_chars != padding_len {
            return None;
        }
    }
    Some(out)
}

pub fn base64_decode(data: &[u8]) -> Vec<u8> {
    base64_decode_strict(data).unwrap_or_default()
}

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

pub fn hex_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() * 2);
    for &b in data {
        out.push(HEX_LOWER[usize::from(b >> 4)]);
        out.push(HEX_LOWER[usize::from(b & 0x0f)]);
    }
    out
}

fn hex_val(ch: u8) -> Option<u8> {
    match ch {
        b'0'..=b'9' => Some(ch - b'0'),
        b'a'..=b'f' => Some(ch - b'a' + 10),
        b'A'..=b'F' => Some(ch - b'A' + 10),
        _ => None,
    }
}

pub fn hex_decode(data: &[u8]) -> Vec<u8> {
    if data.len() % 2 != 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(data.len() / 2);
    for pair in data.chunks_exact(2) {
        match (hex_val(pair[0]), hex_val(pair[1])) {
            (Some(hi), Some(lo)) => out.push((hi << 4) | lo),
            _ => return Vec::new(),
        }
    }
    out
}

fn is_url_safe(ch: u8) -> bool {
    ch.is_ascii_alphanumeric() || ch == b'-' || ch == b'_' || ch == b'.' || ch == b'~'
}

pub fn url_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for &ch in data {
        if is_url_safe(ch) {
            out.push(ch);
        } else {
            out.extend_from_slice(&[b'%', HEX_UPPER[usize::from(ch >> 4)], HEX_UPPER[usize::from(ch & 0x0f)]]);
        }
    }
    out
}

/// `%` and two hexadecimal digits is a byte; `+` is a space; a `%` with fewer than two characters after it is kept.
pub fn url_decode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i: usize = 0;
    while i < data.len() {
        if data[i] == b'%' && i + 2 < data.len() {
            match (hex_val(data[i + 1]), hex_val(data[i + 2])) {
                (Some(hi), Some(lo)) => out.push((hi << 4) | lo),
                _ => return Vec::new(),
            }
            i += 3;
        } else if data[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else {
            out.push(data[i]);
            i += 1;
        }
    }
    out
}

pub fn rot13(data: &[u8]) -> Vec<u8> {
    data.iter()
        .map(|&ch| match ch {
            b'a'..=b'z' => ((ch - b'a' + 13) % 26) + b'a',
            b'A'..=b'Z' => ((ch - b'A' + 13) % 26) + b'A',
            _ => ch,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // the Zig file's test blocks, and the padded decoding Zig answers two bytes long
    #[test]
    fn the_zig_test_blocks() {
        assert_eq!(base64_encode(b"Hello, World!"), b"SGVsbG8sIFdvcmxkIQ==");
        assert_eq!(base64_decode(&base64_encode(b"Softanza Engine")), b"Softanza Engine");
        assert_eq!(base64_decode(b"SGVsbG8sIFdvcmxkIQ=="), b"Hello, World!");
        assert_eq!(base64_decode(b"QQ=="), b"A");
        assert_eq!(base64_decode(b"QR=="), b"");
        assert_eq!(hex_encode(b"AB"), b"4142");
        assert_eq!(hex_decode(&hex_encode(b"Test")), b"Test");
        assert_eq!(url_encode(b"hello world&foo=bar"), b"hello%20world%26foo%3Dbar");
        assert_eq!(url_decode(&url_encode(b"name=Ada&city=Paris")), b"name=Ada&city=Paris");
        assert_eq!(rot13(b"Hello"), b"Uryyb");
        assert_eq!(rot13(&rot13(b"Softanza")), b"Softanza");
    }
}
