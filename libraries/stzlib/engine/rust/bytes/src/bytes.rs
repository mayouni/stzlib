//! A byte buffer: raw byte operations (positions from 1), case, base64, hex and percent encoding.
//!
//! Ported from `engine/src/bytes.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_bytes.zig`. A buffer is an engine object that crosses as a handle. The bridge reads it with
//! `getHandle`, so the null handle 0 is "no buffer": every function takes `Option<&Bytes>` and answers None with the
//! neutral value bytes.zig answers for a null pointer (an empty text, 0, 1 for is_empty, -1 for at, nothing changed).
//! The seam refuses a stale or foreign handle, where `getHandle` read it as no buffer. Every text answer is the whole
//! buffer's, as the bridge sizes its output from the buffer (its fix of 2026-11-02).
//!
//! Three differences from the Zig, each a divergence in the batch's report:
//!
//! * a negative count or size in remove, replace, resize and fill is refused, at the point where bytes.zig converts it
//!   to `usize` with `@intCast`, which stops the host process (ReleaseSafe). fill refuses before it clears the
//!   buffer, so a refused call leaves the buffer as it was. Where bytes.zig returns before that conversion (no buffer,
//!   a position before 1), nothing changes, as in Zig;
//! * a fill or a resize there is no memory for is refused, and the buffer is as it was;
//! * a fill byte outside 0 to 255 is refused, where the bridge's `@intFromFloat` to u8 stops the host.
//!
//! The Zig's buffer is an `ArrayList(u8)` behind a pointer; here a `Vec<u8>` behind a `Mutex`, since Haro lends the
//! object to every call that names its handle.

use std::sync::{Mutex, MutexGuard};

pub struct Bytes {
    data: Mutex<Vec<u8>>,
}

impl Bytes {
    fn lock(&self) -> MutexGuard<'_, Vec<u8>> {
        // the buffer is whole between two statements, so a poisoned lock is taken back
        self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// A count or size bytes.zig converts with `@intCast` to `usize`: a negative one is refused.
fn count_of(n: i32, what: &str) -> Result<usize, String> {
    usize::try_from(n).map_err(|_| format!("the {what} {n} is below 0"))
}

/// A position from 1, as bytes.zig reads it: `pos - 1`, or None for a position before 1.
fn index_of(pos: i32) -> Option<usize> {
    if pos < 1 {
        return None;
    }
    usize::try_from(pos - 1).ok()
}

pub fn new() -> Bytes {
    Bytes { data: Mutex::new(Vec::new()) }
}

pub fn from(data: &[u8]) -> Bytes {
    Bytes { data: Mutex::new(data.to_vec()) }
}

pub fn free(b: Option<Bytes>) {
    drop(b);
}

pub fn data(h: Option<&Bytes>) -> Vec<u8> {
    h.map_or_else(Vec::new, |b| b.lock().clone())
}

pub fn size(h: Option<&Bytes>) -> usize {
    h.map_or(0, |b| b.lock().len())
}

pub fn is_empty(h: Option<&Bytes>) -> i32 {
    match h {
        None => 1,
        Some(b) => {
            if b.lock().is_empty() {
                1
            } else {
                0
            }
        }
    }
}

pub fn clear(h: Option<&Bytes>) {
    if let Some(b) = h {
        b.lock().clear();
    }
}

pub fn append(h: Option<&Bytes>, data: &[u8]) {
    let Some(b) = h else { return };
    if !data.is_empty() {
        b.lock().extend_from_slice(data);
    }
}

pub fn at(h: Option<&Bytes>, idx: i32) -> i32 {
    let Some(b) = h else { return -1 };
    let Some(i) = index_of(idx) else { return -1 };
    b.lock().get(i).map_or(-1, |&x| i32::from(x))
}

pub fn insert(h: Option<&Bytes>, pos: i32, data: &[u8]) {
    let Some(b) = h else { return };
    if data.is_empty() {
        return;
    }
    let Some(p) = index_of(pos) else { return };
    let mut v = b.lock();
    if p > v.len() {
        return;
    }
    v.splice(p..p, data.iter().copied());
}

pub fn remove(h: Option<&Bytes>, pos: i32, count: i32) -> Result<(), String> {
    let Some(b) = h else { return Ok(()) };
    let Some(p) = index_of(pos) else { return Ok(()) };
    let c = count_of(count, "count")?;
    let mut v = b.lock();
    if p >= v.len() {
        return Ok(());
    }
    let end = (p + c).min(v.len());
    v.drain(p..end);
    Ok(())
}

pub fn left(h: Option<&Bytes>, n: i32) -> Vec<u8> {
    let Some(b) = h else { return Vec::new() };
    // a negative count is an empty text, never a panic (bytes.zig)
    let Ok(n) = usize::try_from(n) else { return Vec::new() };
    let v = b.lock();
    let count = n.min(v.len());
    v[..count].to_vec()
}

pub fn right(h: Option<&Bytes>, n: i32) -> Vec<u8> {
    let Some(b) = h else { return Vec::new() };
    let Ok(n) = usize::try_from(n) else { return Vec::new() };
    let v = b.lock();
    let count = n.min(v.len());
    let start = v.len() - count;
    v[start..].to_vec()
}

pub fn mid(h: Option<&Bytes>, pos: i32, count: i32) -> Vec<u8> {
    let Some(b) = h else { return Vec::new() };
    if pos < 1 || count < 0 {
        return Vec::new();
    }
    let (Some(p), Ok(c)) = (index_of(pos), usize::try_from(count)) else { return Vec::new() };
    let v = b.lock();
    if p >= v.len() {
        return Vec::new();
    }
    let end = (p + c).min(v.len());
    v[p..end].to_vec()
}

pub fn fill(h: Option<&Bytes>, val: u16, count: i32) -> Result<(), String> {
    // the bridge converts the byte before it calls bytes.zig, whatever the handle
    let byte = u8::try_from(val).map_err(|_| format!("argument 2 is {val}, and a byte is 0 to 255"))?;
    let Some(b) = h else { return Ok(()) };
    let n = count_of(count, "count")?;
    // the new content is made before the old one goes: a refused fill leaves the buffer as it was
    let mut filled = stz_seam::room(Some(n))?;
    filled.resize(n, byte);
    *b.lock() = filled;
    Ok(())
}

pub fn replace(h: Option<&Bytes>, pos: i32, count: i32, data: &[u8]) -> Result<(), String> {
    let Some(b) = h else { return Ok(()) };
    let Some(p) = index_of(pos) else { return Ok(()) };
    let c = count_of(count, "count")?;
    let mut v = b.lock();
    if p >= v.len() {
        return Ok(());
    }
    let end = (p + c).min(v.len());
    v.drain(p..end);
    if !data.is_empty() {
        v.splice(p..p, data.iter().copied());
    }
    Ok(())
}

pub fn resize(h: Option<&Bytes>, n: i32) -> Result<(), String> {
    let Some(b) = h else { return Ok(()) };
    let new_len = count_of(n, "size")?;
    // growing appends zeros, shrinking keeps the first new_len bytes
    let mut v = b.lock();
    let more = new_len.saturating_sub(v.len());
    // room to grow again when there is some, the size asked when there is not
    v.try_reserve(more)
        .or_else(|_| v.try_reserve_exact(more))
        .map_err(|_| format!("the buffer would be {new_len} bytes, and there is no memory for it"))?;
    v.resize(new_len, 0);
    Ok(())
}

/// ascii.zig's `caseInto`: a-z to A-Z (or the reverse), every other byte as it is.
fn case_into(src: &[u8], to_upper: bool) -> Vec<u8> {
    src.iter().map(|&c| if to_upper { c.to_ascii_uppercase() } else { c.to_ascii_lowercase() }).collect()
}

pub fn to_lower(h: Option<&Bytes>) -> Vec<u8> {
    h.map_or_else(Vec::new, |b| case_into(&b.lock(), false))
}

pub fn to_upper(h: Option<&Bytes>) -> Vec<u8> {
    h.map_or_else(Vec::new, |b| case_into(&b.lock(), true))
}

// ---- base64: Zig's std.base64.standard, the alphabet A-Z a-z 0-9 + / and = padding -----------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn b64_index(c: u8) -> Option<u32> {
    B64.iter().position(|&x| x == c).and_then(|i| u32::try_from(i).ok())
}

/// The low 6 bits of `x`, as an index of the alphabet.
fn b64_char(x: u32) -> u8 {
    B64[usize::try_from(x & 63).unwrap_or(0)]
}

fn encode_base64(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len().div_ceil(3) * 4);
    for chunk in src.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = chunk.get(1).map_or(0, |&x| u32::from(x));
        let b2 = chunk.get(2).map_or(0, |&x| u32::from(x));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(b64_char(n >> 18));
        out.push(b64_char(n >> 12));
        out.push(if chunk.len() > 1 { b64_char(n >> 6) } else { b'=' });
        out.push(if chunk.len() > 2 { b64_char(n) } else { b'=' });
    }
    out
}

/// Zig's `Base64Decoder.decode` with `calcSizeForSlice` before it: the length a multiple of 4, every character of the
/// alphabet until the first =, then only = and exactly as many as the bits left need, and those bits all 0. None for
/// any other text.
fn decode_base64(src: &[u8]) -> Option<Vec<u8>> {
    if src.len() % 4 != 0 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    let mut acc: u32 = 0; // Zig's u12
    let mut acc_len: u32 = 0;
    let mut leftover: Option<usize> = None;
    for (i, &c) in src.iter().enumerate() {
        match b64_index(c) {
            Some(d) => {
                acc = ((acc << 6) + d) & 0xFFF;
                acc_len += 6;
                if acc_len >= 8 {
                    acc_len -= 8;
                    out.push(u8::try_from((acc >> acc_len) & 0xFF).unwrap_or(0));
                }
            }
            None => {
                if c != b'=' {
                    return None;
                }
                leftover = Some(i);
                break;
            }
        }
    }
    if acc_len > 4 || (acc & ((1u32 << acc_len) - 1)) != 0 {
        return None;
    }
    if let Some(at) = leftover {
        let padding_len = usize::try_from(acc_len / 2).unwrap_or(0);
        let pad = &src[at..];
        if pad.iter().any(|&c| c != b'=') || pad.len() != padding_len {
            return None;
        }
    }
    Some(out)
}

pub fn to_base64(h: Option<&Bytes>) -> Vec<u8> {
    h.map_or_else(Vec::new, |b| encode_base64(&b.lock()))
}

pub fn from_base64(h: Option<&Bytes>, encoded: &[u8]) -> i32 {
    let Some(b) = h else { return 0 };
    if encoded.is_empty() {
        return 0;
    }
    match decode_base64(encoded) {
        Some(decoded) => {
            *b.lock() = decoded;
            1
        }
        None => 0,
    }
}

// ---- hex --------------------------------------------------------------------------------------------------------------

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

pub fn to_hex(h: Option<&Bytes>) -> Vec<u8> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let Some(b) = h else { return Vec::new() };
    let v = b.lock();
    let mut out = Vec::with_capacity(v.len() * 2);
    for &byte in v.iter() {
        out.push(HEX[usize::from(byte >> 4)]);
        out.push(HEX[usize::from(byte & 0x0f)]);
    }
    out
}

/// As bytes.zig: 0 for no buffer, an empty text or an odd length (the buffer untouched); otherwise the buffer is
/// emptied and filled pair by pair, and a pair that is not hex answers 0 with the pairs before it kept.
pub fn from_hex(h: Option<&Bytes>, hex: &[u8]) -> i32 {
    let Some(b) = h else { return 0 };
    if hex.is_empty() || hex.len() % 2 != 0 {
        return 0;
    }
    let mut v = b.lock();
    v.clear();
    for pair in hex.chunks(2) {
        let (Some(hi), Some(lo)) = (hex_val(pair[0]), hex_val(pair[1])) else { return 0 };
        v.push((hi << 4) | lo);
    }
    1
}

// ---- percent encoding -------------------------------------------------------------------------------------------------

fn is_unreserved(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c == b'.' || c == b'~'
}

pub fn to_percent(h: Option<&Bytes>) -> Vec<u8> {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let Some(b) = h else { return Vec::new() };
    let v = b.lock();
    let mut out = Vec::with_capacity(v.len());
    for &c in v.iter() {
        if is_unreserved(c) {
            out.push(c);
        } else {
            out.push(b'%');
            out.push(HEX[usize::from(c >> 4)]);
            out.push(HEX[usize::from(c & 0x0f)]);
        }
    }
    out
}

/// As bytes.zig: each % with two hex digits after it (and a byte after those, the Zig's `i + 2 < len`) is the byte they
/// name; every other byte is kept as it is.
pub fn from_percent(h: Option<&Bytes>, encoded: &[u8]) -> i32 {
    let Some(b) = h else { return 0 };
    let mut v = b.lock();
    v.clear();
    let mut i: usize = 0;
    while i < encoded.len() {
        if encoded[i] == b'%' && i + 2 < encoded.len() {
            match (hex_val(encoded[i + 1]), hex_val(encoded[i + 2])) {
                (Some(hi), Some(lo)) => {
                    v.push((hi << 4) | lo);
                    i += 3;
                }
                _ => {
                    v.push(encoded[i]);
                    i += 1;
                }
            }
        } else {
            v.push(encoded[i]);
            i += 1;
        }
    }
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    // The fifteen test blocks of bytes.zig, and the divergences.
    #[test]
    fn the_test_blocks_of_bytes_zig() {
        let b = from(b"hello");
        assert_eq!(size(Some(&b)), 5);
        assert_eq!(at(Some(&b), 1), i32::from(b'h'));

        let w = from(b"Hello World");
        let enc = to_base64(Some(&w));
        assert_eq!(enc, b"SGVsbG8gV29ybGQ=");
        let b2 = new();
        assert_eq!(from_base64(Some(&b2), &enc), 1);
        assert_eq!(size(Some(&b2)), 11);

        let ab = from(b"AB");
        assert_eq!(to_hex(Some(&ab)), b"4142");
        assert_eq!(from_hex(Some(&b2), b"4142"), 1);
        assert_eq!(size(Some(&b2)), 2);

        let e = new();
        assert_eq!(is_empty(Some(&e)), 1);
        append(Some(&e), b"abc");
        assert_eq!(size(Some(&e)), 3);
        clear(Some(&e));
        assert_eq!(size(Some(&e)), 0);

        let ac = from(b"ac");
        insert(Some(&ac), 2, b"b");
        assert_eq!(at(Some(&ac), 2), i32::from(b'b'));

        let r = from(b"abcde");
        remove(Some(&r), 2, 2).unwrap();
        assert_eq!(data(Some(&r)), b"ade");

        assert_eq!(left(Some(&b), 3), b"hel");
        assert_eq!(right(Some(&b), 2), b"lo");
        assert_eq!(mid(Some(&b), 2, 3), b"ell");

        let f = new();
        fill(Some(&f), 0xFF, 4).unwrap();
        assert_eq!(at(Some(&f), 1), 0xFF);

        let z = from(b"abc");
        resize(Some(&z), 5).unwrap();
        assert_eq!(at(Some(&z), 4), 0);
        resize(Some(&z), 2).unwrap();
        assert_eq!(size(Some(&z)), 2);

        let u = from(b"Hello");
        assert_eq!(to_upper(Some(&u)), b"HELLO");
        assert_eq!(to_lower(Some(&u)), b"hello");

        let p = from(b"a b&c");
        let pe = to_percent(Some(&p));
        assert_eq!(pe, b"a%20b%26c");
        assert_eq!(from_percent(Some(&b2), &pe), 1);
        assert_eq!(data(Some(&b2)), b"a b&c");

        let x = from(b"abcde");
        replace(Some(&x), 2, 2, b"XY").unwrap();
        assert_eq!(data(Some(&x)), b"aXYde");

        assert_eq!(at(Some(&ab), 0), -1);
        assert_eq!(at(Some(&ab), 3), -1);
        assert_eq!(at(None, 1), -1);
        assert_eq!(size(None), 0);
        assert_eq!(is_empty(None), 1);

        // the strict decoder, and the divergences
        let k = from(b"keep");
        for bad in [&b"abc"[..], b"ab!=", b"QR==", b"Q===", b"===="] {
            assert_eq!(from_base64(Some(&k), bad), 0);
        }
        assert_eq!(data(Some(&k)), b"keep");
        assert_eq!(from_percent(Some(&k), b"%41%4a%zz%4"), 1);
        assert_eq!(data(Some(&k)), b"AJ%zz%4");
        let c = from(b"abc");
        assert!(fill(Some(&c), 65, -1).is_err());
        assert_eq!(data(Some(&c)), b"abc");
        assert!(fill(Some(&c), 256, 1).is_err());
        assert!(remove(Some(&c), 1, -1).is_err());
        assert!(remove(Some(&c), 0, -1).is_ok());
        assert!(resize(None, -1).is_ok());
    }
}
