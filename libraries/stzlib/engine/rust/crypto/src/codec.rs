//! Base64 and hex as Zig's std.base64 and std.fmt read and write them (Zig 0.15.2, the engine's), so a text the Zig
//! group refused is refused here and a text it read is read the same: an input whose length cannot be base64, a byte
//! outside the alphabet, padding in the wrong place or of the wrong count, and leftover bits that are not zero.

const STD: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode(src: &[u8], alphabet: &[u8; 64], pad: bool) -> String {
    let mut out = String::with_capacity(src.len().div_ceil(3) * 4);
    for chunk in src.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let idx = [b0 >> 2, ((b0 & 3) << 4) | (b1 >> 4), ((b1 & 15) << 2) | (b2 >> 6), b2 & 63];
        let n = chunk.len() + 1;
        for (k, i) in idx.iter().enumerate() {
            if k < n {
                out.push(char::from(alphabet[usize::from(*i)]));
            } else if pad {
                out.push('=');
            }
        }
    }
    out
}

/// std.base64.standard.Encoder: the standard alphabet, padded.
pub fn std_encode(src: &[u8]) -> String {
    encode(src, STD, true)
}

/// std.base64.standard_no_pad.Encoder (the PHC strings of argon2).
pub fn std_nopad_encode(src: &[u8]) -> String {
    encode(src, STD, false)
}

/// std.base64.url_safe_no_pad.Encoder: the URL alphabet, unpadded (JWS, JWK, WebAuthn).
pub fn url_encode(src: &[u8]) -> String {
    encode(src, URL, false)
}

fn index(alphabet: &[u8; 64], c: u8) -> Option<u32> {
    alphabet.iter().position(|a| *a == c).and_then(|p| u32::try_from(p).ok())
}

/// Base64Decoder.calcSizeForSlice then decode, for a decoder with or without padding.
fn decode(src: &[u8], alphabet: &[u8; 64], pad: bool) -> Option<Vec<u8>> {
    let leftover = src.len() % 4;
    if pad {
        if leftover != 0 {
            return None;
        }
    } else if leftover == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(src.len() / 4 * 3 + 3);
    let mut acc: u32 = 0;
    let mut acc_len: u32 = 0;
    let mut pad_at: Option<usize> = None;
    for (i, c) in src.iter().enumerate() {
        let Some(d) = index(alphabet, *c) else {
            if pad && *c == b'=' {
                pad_at = Some(i);
                break;
            }
            return None;
        };
        acc = ((acc << 6) | d) & 0xFFF;
        acc_len += 6;
        if acc_len >= 8 {
            acc_len -= 8;
            out.push(u8::try_from((acc >> acc_len) & 0xFF).ok()?);
        }
    }
    if acc_len > 4 || (acc & ((1 << acc_len) - 1)) != 0 {
        return None;
    }
    if let Some(at) = pad_at {
        let padding_len = usize::try_from(acc_len / 2).ok()?;
        let rest = &src[at..];
        if rest.iter().any(|c| *c != b'=') || rest.len() != padding_len {
            return None;
        }
    }
    Some(out)
}

/// std.base64.standard.Decoder (XML signatures, certificates).
pub fn std_decode(src: &[u8]) -> Option<Vec<u8>> {
    decode(src, STD, true)
}

/// std.base64.standard_no_pad.Decoder (the salt and hash of a PHC string).
pub fn std_nopad_decode(src: &[u8]) -> Option<Vec<u8>> {
    decode(src, STD, false)
}

/// The groups' `b64UrlDecode`: base64url with any trailing '=' dropped first, then url_safe_no_pad. `cap` is the
/// buffer the Zig function decoded into: a longer result is refused, as there.
pub fn url_decode_capped(src: &[u8], cap: usize) -> Option<Vec<u8>> {
    let mut end = src.len();
    while end > 0 && src[end - 1] == b'=' {
        end -= 1;
    }
    let s = &src[..end];
    // calcSizeForSlice before decoding: the size alone can refuse
    let size = s.len() / 4 * 3 + (s.len() % 4) * 3 / 4;
    if s.len() % 4 == 1 || size > cap {
        return None;
    }
    decode(s, URL, false)
}

/// The same with no buffer: what the group answers whole where Zig's buffer emptied the answer.
pub fn url_decode(src: &[u8]) -> Option<Vec<u8>> {
    url_decode_capped(src, usize::MAX)
}

const HEX: &[u8; 16] = b"0123456789abcdef";

/// Lowercase hex.
pub fn hex(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() * 2);
    for b in src {
        out.push(HEX[usize::from(b >> 4)]);
        out.push(HEX[usize::from(b & 15)]);
    }
    out
}

/// A hex digit, either case (crypto.zig's `hexNibble`, and what std.fmt.hexToBytes accepts).
pub fn nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// std.fmt.hexToBytes over the whole text: None for an odd length or a byte that is no hex digit.
pub fn unhex(src: &[u8]) -> Option<Vec<u8>> {
    if src.len() % 2 != 0 {
        return None;
    }
    src.chunks(2).map(|p| Some((nibble(p[0])? << 4) | nibble(p[1])?)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_reads_as_zig_reads() {
        assert_eq!(url_encode(b"{\"sub\":\"dana\"}"), "eyJzdWIiOiJkYW5hIn0");
        assert_eq!(url_decode(b"eyJzdWIiOiJkYW5hIn0").unwrap(), b"{\"sub\":\"dana\"}");
        assert_eq!(url_decode(b"eyJzdWIiOiJkYW5hIn0=").unwrap(), b"{\"sub\":\"dana\"}");
        assert!(url_decode(b"A").is_none());
        assert!(url_decode(b"AB").is_none()); // leftover bits 0001
        assert_eq!(url_decode(b"AA").unwrap(), [0]);
        assert!(url_decode(b"!!!").is_none());
        assert_eq!(std_encode(b"ab"), "YWI=");
        assert_eq!(std_decode(b"YWI=").unwrap(), b"ab");
        assert!(std_decode(b"YWI").is_none());
        assert!(std_decode(b"YW==").is_none()); // leftover bits not zero
        assert!(std_decode(b"Y===").is_none());
        assert!(std_decode(b"YQ=a").is_none());
        assert_eq!(std_decode(b"YQ==").unwrap(), b"a");
        assert_eq!(std_nopad_decode(b"c29tZXNhbHQ").unwrap(), b"somesalt");
        assert!(url_decode_capped(b"AAAAAAAA", 5).is_none());
        assert_eq!(unhex(b"0aFf").unwrap(), [10, 255]);
        assert!(unhex(b"0g").is_none());
    }
}
