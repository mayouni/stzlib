//! Small pieces the protocol needs and the standard library has not: Zig's integer parsing, base64, SHA-1 (the
//! handshake's accept key), random bytes from the operating system (keys and masks), the header and token lookups of
//! ws.zig.

/// An unsigned integer as Zig's std.fmt.parseInt(T, s, 10) reads it: an optional sign, decimal digits, `_` between
/// digits taken and skipped (never first or last); a minus only before a value of 0; None for anything else or a
/// value past `max`.
pub fn parse_uint(s: &[u8], max: u64) -> Option<u64> {
    let (neg, digits) = match s.first() {
        None => return None,
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        Some(_) => (false, s),
    };
    let (Some(&first), Some(&last)) = (digits.first(), digits.last()) else { return None };
    if first == b'_' || last == b'_' {
        return None;
    }
    let mut acc: u64 = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = u64::from(c - b'0');
        if acc != 0 {
            acc = acc.checked_mul(10)?;
        } else if neg {
            if d != 0 {
                return None;
            }
            continue;
        }
        acc = acc.checked_add(d)?;
        if acc > max {
            return None;
        }
    }
    Some(acc)
}

pub fn parse_u8(s: &[u8]) -> Option<u8> {
    parse_uint(s, u64::from(u8::MAX)).and_then(|v| u8::try_from(v).ok())
}

pub fn parse_u16(s: &[u8]) -> Option<u16> {
    parse_uint(s, u64::from(u16::MAX)).and_then(|v| u16::try_from(v).ok())
}

pub fn parse_usize(s: &[u8]) -> Option<usize> {
    parse_uint(s, u64::MAX).and_then(|v| usize::try_from(v).ok())
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let idx = |shift: u32| usize::try_from((n >> shift) & 63).unwrap_or(0);
        out.push(char::from(B64[idx(18)]));
        out.push(char::from(B64[idx(12)]));
        out.push(if chunk.len() > 1 { char::from(B64[idx(6)]) } else { '=' });
        out.push(if chunk.len() > 2 { char::from(B64[idx(0)]) } else { '=' });
    }
    out
}

/// Decodes padded standard base64; None when a character is outside the alphabet or the padding is wrong.
pub fn base64_decode(s: &[u8]) -> Option<Vec<u8>> {
    if s.len() % 4 != 0 {
        return None;
    }
    let val = |c: u8| B64.iter().position(|&b| b == c).and_then(|p| u32::try_from(p).ok());
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let quads = s.len() / 4;
    for (qi, q) in s.chunks(4).enumerate() {
        let last = qi + 1 == quads;
        let pad = q.iter().rev().take_while(|&&c| c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut n: u32 = 0;
        for (i, &c) in q.iter().enumerate() {
            let v = if i >= 4 - pad { 0 } else { val(c)? };
            n = (n << 6) | v;
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..4 - pad]);
    }
    Some(out)
}

/// SHA-1 (FIPS 180-4), for Sec-WebSocket-Accept only.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = u64::try_from(data.len()).unwrap_or(u64::MAX).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// The GUID RFC 6455 joins to a key.
pub const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// Sec-WebSocket-Accept for a key: base64(SHA-1(key ++ GUID)), 28 characters.
pub fn accept_key(key: &[u8]) -> String {
    let mut v = key.to_vec();
    v.extend_from_slice(GUID.as_bytes());
    base64(&sha1(&v))
}

/// Fills `buf` from the operating system's cryptographic random source, as Zig's std.crypto.random is seeded.
#[cfg(windows)]
pub fn random(buf: &mut [u8]) {
    use std::ffi::c_void;
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(algorithm: *mut c_void, buffer: *mut u8, length: u32, flags: u32) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 0x0000_0002;
    let len = u32::try_from(buf.len()).unwrap_or(u32::MAX);
    // SAFETY: buffer and length name `buf`, owned and writable for the call; a null algorithm handle with this flag is
    // the documented way to ask for the system's generator. A failure leaves the bytes as they were.
    let _ = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), len, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
}

#[cfg(not(windows))]
pub fn random(buf: &mut [u8]) {
    use std::io::Read;
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(buf);
    }
}

fn trim(s: &[u8]) -> &[u8] {
    let start = s.iter().position(|c| *c != b' ' && *c != b'\t').unwrap_or(s.len());
    let end = s.iter().rposition(|c| *c != b' ' && *c != b'\t').map_or(start, |e| e + 1);
    &s[start..end]
}

/// The value of header `name` in a header block (after its first line), case-insensitive name, value trimmed.
pub fn header_value<'b>(block: &'b [u8], name: &[u8]) -> Option<&'b [u8]> {
    let mut lines = SplitCrlf { rest: Some(block) };
    let _ = lines.next();
    for line in lines {
        let Some(colon) = line.iter().position(|&c| c == b':') else { continue };
        if trim(&line[..colon]).eq_ignore_ascii_case(name) {
            return Some(trim(&line[colon + 1..]));
        }
    }
    None
}

/// True when a comma-separated token list holds `token` (case-insensitive).
pub fn has_token(list: &[u8], token: &[u8]) -> bool {
    list.split(|&c| c == b',').any(|t| trim(t).eq_ignore_ascii_case(token))
}

pub fn trim_ws(s: &[u8]) -> &[u8] {
    trim(s)
}

struct SplitCrlf<'r> {
    rest: Option<&'r [u8]>,
}

impl<'r> Iterator for SplitCrlf<'r> {
    type Item = &'r [u8];
    fn next(&mut self) -> Option<&'r [u8]> {
        let s = self.rest?;
        match s.windows(2).position(|w| w == b"\r\n") {
            Some(i) => {
                self.rest = Some(&s[i + 2..]);
                Some(&s[..i])
            }
            None => {
                self.rest = None;
                Some(s)
            }
        }
    }
}

pub fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::{accept_key, base64_decode, has_token, header_value};

    #[test]
    fn the_rfc_sample_key() {
        assert_eq!(accept_key(b"dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_ne!(accept_key(b"dGhlIHNhbXBsZSBub25jZR=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(base64_decode(b"dGhlIHNhbXBsZSBub25jZQ==").map(|v| v.len()), Some(16));
        assert!(base64_decode(b"short").is_none());
    }

    #[test]
    fn headers_and_tokens() {
        let head = b"HTTP/1.1 101 Switching\r\nupgrade: WebSocket\r\nConnection: keep-alive, Upgrade\r\n\r\n";
        assert_eq!(header_value(head, b"Upgrade"), Some(&b"WebSocket"[..]));
        assert!(has_token(header_value(head, b"connection").unwrap(), b"upgrade"));
        assert!(!has_token(header_value(head, b"connection").unwrap(), b"close"));
        assert!(header_value(head, b"Sec-WebSocket-Accept").is_none());
    }
}
