//! Part F of STRING-SPLIT-01: the encode functions of the string group, ported from `engine/src/string/encode.zig` and
//! their bridges in `ring_bridge_string.zig` at stzlib 9f08c4dec, function for function.
//!
//! Units: every function reads and writes BYTES. Hex, base64, binary, URL and HTML forms are byte forms; the ciphers
//! (Caesar, Atbash, Vigenere) move ASCII letters only, ROT47 the printable ASCII bytes, XOR every byte; `quote` wraps
//! with one byte, the first of its quote text read as a C string (NUL for the empty text). `hash` is the 64-bit
//! FNV-1a of the bytes answered as a double (rounded to the nearest double, as Zig's @floatFromInt rounds it);
//! `entropy` is the Shannon entropy in bits per byte times 100, truncated.
//!
//! Zig hashes with `std.crypto` (SHA-256, MD5, BLAKE3, HMAC-SHA256); the standard library of Rust has none, so the
//! four are written here, from FIPS 180-4, RFC 1321, the BLAKE3 specification and RFC 2104, and checked against
//! digests Zig 0.15.2's std computed (the unit tests below).
//!
//! Differences from the Zig column: none known. `zigzag` visits only the rails a text can fill, which answers the same
//! text as Zig's walk over every rail.

use crate::core::{StzString, str_from};

fn own(v: Vec<u8>) -> Option<StzString> {
    Some(StzString::from_vec(v))
}

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";

fn hex_lower(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX_LOWER[usize::from(b >> 4)]);
        out.push(HEX_LOWER[usize::from(b & 0x0F)]);
    }
    out
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'A'..=b'F' => Some(c - b'A' + 10),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

/// A key passed with its length as a c_int by the bridge.
fn c_len(t: &[u8]) -> i32 {
    i32::try_from(t.len()).expect("a text past 2^31 bytes")
}

// ---- URL ---------------------------------------------------------------------------------------------------------------

fn is_unreserved(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'~')
}

/// Each byte but the unreserved ones (letters, digits, - _ . ~) as %XX, capital hex.
pub fn string_url_encode(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    let hex = b"0123456789ABCDEF";
    let mut out = Vec::with_capacity(buf.len());
    for &b in buf.iter() {
        if is_unreserved(b) {
            out.push(b);
        } else {
            out.extend_from_slice(&[b'%', hex[usize::from(b >> 4)], hex[usize::from(b & 0x0F)]]);
        }
    }
    own(out)
}

/// Each %XX with two hex digits as its byte; anything else as it is.
pub fn string_url_decode(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let buf = s.slice();
    let mut out = Vec::with_capacity(buf.len());
    let mut i = 0;
    while i < buf.len() {
        if buf[i] == b'%' && i + 2 < buf.len() {
            if let (Some(hi), Some(lo)) = (hex_val(buf[i + 1]), hex_val(buf[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(buf[i]);
        i += 1;
    }
    own(out)
}

// ---- hashes ------------------------------------------------------------------------------------------------------------

/// The 64-bit FNV-1a of the bytes, as the double nearest it; 0 for no string.
pub fn string_hash(h: Option<&StzString>) -> f64 {
    let Some(s) = h else { return 0.0 };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in s.slice().iter() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // the double nearest the integer, as Zig's @floatFromInt (int to float, not a narrowing)
    hash as f64
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01,
    0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc,
    0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147,
    0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08,
    0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

/// The IV of SHA-256, which BLAKE3 takes as its own.
const IV: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

fn word_be(b: &[u8]) -> u32 {
    u32::from_be_bytes(b.try_into().expect("four bytes"))
}

fn word_le(b: &[u8]) -> u32 {
    u32::from_le_bytes(b.try_into().expect("four bytes"))
}

/// The message padded for a 64-byte block hash: 0x80, zeros, then the bit length (big-endian for SHA-256,
/// little-endian for MD5).
fn md_padded(data: &[u8], big_endian: bool) -> Vec<u8> {
    let bits = u64::try_from(data.len()).expect("a length past u64").wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&if big_endian { bits.to_be_bytes() } else { bits.to_le_bytes() });
    msg
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hs = IV;
    for block in md_padded(data, true).chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = word_be(c);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = hs;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (x, y) in hs.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 32];
    for (o, w) in out.chunks_exact_mut(4).zip(hs) {
        o.copy_from_slice(&w.to_be_bytes());
    }
    out
}

const MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4,
    11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

/// floor(|sin(i + 1)| * 2^32), RFC 1321's table.
const MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8, 0x8b44f7af,
    0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa,
    0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8,
    0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244, 0x432aff97,
    0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1,
    0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];

fn md5(data: &[u8]) -> [u8; 16] {
    let mut st: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    for block in md_padded(data, false).chunks_exact(64) {
        let mut m = [0u32; 16];
        for (i, c) in block.chunks_exact(4).enumerate() {
            m[i] = word_le(c);
        }
        let [mut a, mut b, mut c, mut d] = st;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f2 = f.wrapping_add(a).wrapping_add(MD5_K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f2.rotate_left(MD5_S[i]));
        }
        for (x, y) in st.iter_mut().zip([a, b, c, d]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 16];
    for (o, w) in out.chunks_exact_mut(4).zip(st) {
        o.copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// HMAC-SHA256 (RFC 2104): a key past one block is hashed first.
fn hmac_sha256(msg: &[u8], key: &[u8]) -> [u8; 32] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..32].copy_from_slice(&sha256(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).chain(msg.iter().copied()).collect();
    let inner_hash = sha256(&inner);
    let outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).chain(inner_hash.iter().copied()).collect();
    sha256(&outer)
}

// BLAKE3, the specification's reference construction: 1,024-byte chunks of 64-byte blocks, a binary tree of parents.

const B3_BLOCK: usize = 64;
const B3_CHUNK: usize = 1024;
const CHUNK_START: u32 = 1;
const CHUNK_END: u32 = 2;
const PARENT: u32 = 4;
const ROOT: u32 = 8;
const MSG_PERMUTATION: [usize; 16] = [2, 6, 3, 10, 7, 0, 4, 13, 1, 11, 12, 5, 9, 14, 15, 8];

fn b3_g(st: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize, mx: u32, my: u32) {
    st[a] = st[a].wrapping_add(st[b]).wrapping_add(mx);
    st[d] = (st[d] ^ st[a]).rotate_right(16);
    st[c] = st[c].wrapping_add(st[d]);
    st[b] = (st[b] ^ st[c]).rotate_right(12);
    st[a] = st[a].wrapping_add(st[b]).wrapping_add(my);
    st[d] = (st[d] ^ st[a]).rotate_right(8);
    st[c] = st[c].wrapping_add(st[d]);
    st[b] = (st[b] ^ st[c]).rotate_right(7);
}

fn b3_compress(cv: &[u32; 8], block: &[u32; 16], counter: u64, block_len: usize, flags: u32) -> [u32; 16] {
    let lo = u32::try_from(counter & 0xFFFF_FFFF).expect("masked to 32 bits");
    let hi = u32::try_from(counter >> 32).expect("the high 32 bits");
    let len = u32::try_from(block_len).expect("a block of at most 64 bytes");
    let mut st = [
        cv[0], cv[1], cv[2], cv[3], cv[4], cv[5], cv[6], cv[7], IV[0], IV[1], IV[2], IV[3], lo, hi, len, flags,
    ];
    let mut m = *block;
    for round in 0..7 {
        b3_g(&mut st, 0, 4, 8, 12, m[0], m[1]);
        b3_g(&mut st, 1, 5, 9, 13, m[2], m[3]);
        b3_g(&mut st, 2, 6, 10, 14, m[4], m[5]);
        b3_g(&mut st, 3, 7, 11, 15, m[6], m[7]);
        b3_g(&mut st, 0, 5, 10, 15, m[8], m[9]);
        b3_g(&mut st, 1, 6, 11, 12, m[10], m[11]);
        b3_g(&mut st, 2, 7, 8, 13, m[12], m[13]);
        b3_g(&mut st, 3, 4, 9, 14, m[14], m[15]);
        if round < 6 {
            let mut p = [0u32; 16];
            for (i, &src) in MSG_PERMUTATION.iter().enumerate() {
                p[i] = m[src];
            }
            m = p;
        }
    }
    for i in 0..8 {
        st[i] ^= st[i + 8];
        st[i + 8] ^= cv[i];
    }
    st
}

fn b3_words(bytes: &[u8]) -> [u32; 16] {
    let mut padded = [0u8; B3_BLOCK];
    padded[..bytes.len()].copy_from_slice(bytes);
    let mut w = [0u32; 16];
    for (i, c) in padded.chunks_exact(4).enumerate() {
        w[i] = word_le(c);
    }
    w
}

fn first8(st: &[u32; 16]) -> [u32; 8] {
    let mut cv = [0u32; 8];
    cv.copy_from_slice(&st[..8]);
    cv
}

/// The last compression of a node, kept to be finished as a chaining value or as the root.
struct B3Output {
    cv: [u32; 8],
    block: [u32; 16],
    counter: u64,
    block_len: usize,
    flags: u32,
}

impl B3Output {
    fn chaining_value(&self) -> [u32; 8] {
        first8(&b3_compress(&self.cv, &self.block, self.counter, self.block_len, self.flags))
    }

    fn root_32(&self) -> [u8; 32] {
        let st = b3_compress(&self.cv, &self.block, 0, self.block_len, self.flags | ROOT);
        let mut out = [0u8; 32];
        for (o, w) in out.chunks_exact_mut(4).zip(&st[..8]) {
            o.copy_from_slice(&w.to_le_bytes());
        }
        out
    }
}

/// The output of one chunk (up to 1,024 bytes, at least one block, the empty input one empty block).
fn b3_chunk_output(chunk: &[u8], counter: u64) -> B3Output {
    let mut cv = IV;
    let mut blocks: Vec<&[u8]> = chunk.chunks(B3_BLOCK).collect();
    if blocks.is_empty() {
        blocks.push(&[]);
    }
    let last = blocks.len() - 1;
    for (i, b) in blocks[..last].iter().enumerate() {
        let start = if i == 0 { CHUNK_START } else { 0 };
        cv = first8(&b3_compress(&cv, &b3_words(b), counter, B3_BLOCK, start));
    }
    let start = if last == 0 { CHUNK_START } else { 0 };
    B3Output { cv, block: b3_words(blocks[last]), counter, block_len: blocks[last].len(), flags: start | CHUNK_END }
}

fn b3_parent(left: &[u32; 8], right: &[u32; 8]) -> B3Output {
    let mut block = [0u32; 16];
    block[..8].copy_from_slice(left);
    block[8..].copy_from_slice(right);
    B3Output { cv: IV, block, counter: 0, block_len: B3_BLOCK, flags: PARENT }
}

fn blake3(data: &[u8]) -> [u8; 32] {
    let chunks: Vec<&[u8]> = data.chunks(B3_CHUNK).collect();
    if chunks.len() <= 1 {
        return b3_chunk_output(chunks.first().copied().unwrap_or(&[]), 0).root_32();
    }
    // every chunk but the last merged into the stack of subtree chaining values as it completes
    let mut stack: Vec<[u32; 8]> = Vec::new();
    let last = chunks.len() - 1;
    for (i, c) in chunks[..last].iter().enumerate() {
        let counter = u64::try_from(i).expect("a chunk count past u64");
        let mut cv = b3_chunk_output(c, counter).chaining_value();
        let mut total = counter + 1;
        while total & 1 == 0 {
            let left = stack.pop().expect("a left subtree");
            cv = b3_parent(&left, &cv).chaining_value();
            total >>= 1;
        }
        stack.push(cv);
    }
    let mut out = b3_chunk_output(chunks[last], u64::try_from(last).expect("a chunk count past u64"));
    while let Some(left) = stack.pop() {
        out = b3_parent(&left, &out.chaining_value());
    }
    out.root_32()
}

pub fn string_sha256(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    str_from(&hex_lower(&sha256(&s.slice())))
}

pub fn string_md5(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    str_from(&hex_lower(&md5(&s.slice())))
}

pub fn string_blake3(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    str_from(&hex_lower(&blake3(&s.slice())))
}

/// HMAC-SHA256 of the string under the key, in lowercase hex; None for the empty key.
pub fn string_hmac_sha256(h: Option<&StzString>, key: &[u8]) -> Option<StzString> {
    let s = h?;
    if c_len(key) <= 0 {
        return None;
    }
    str_from(&hex_lower(&hmac_sha256(&s.slice(), key)))
}

// ---- hex -------------------------------------------------------------------------------------------------------------

/// Each byte as two lowercase hex digits.
pub fn string_encode_hex(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    own(hex_lower(&s.slice()))
}

/// Each pair of hex digits as its byte; a pair that is not one is skipped, a last odd digit dropped.
pub fn string_decode_hex(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::with_capacity(src.len() / 2);
    let mut i = 0;
    while i + 1 < src.len() {
        if let (Some(hi), Some(lo)) = (hex_val(src[i]), hex_val(src[i + 1])) {
            out.push((hi << 4) | lo);
        }
        i += 2;
    }
    own(out)
}

pub fn string_to_hex(h: Option<&StzString>) -> Option<StzString> {
    string_encode_hex(h)
}

pub fn string_from_hex(h: Option<&StzString>) -> Option<StzString> {
    string_decode_hex(h)
}

// ---- HTML --------------------------------------------------------------------------------------------------------------

/// & < > " ' as &amp; &lt; &gt; &quot; &#39;.
pub fn string_escape_html(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    let mut out = Vec::with_capacity(src.len());
    for &c in src.iter() {
        match c {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'"' => out.extend_from_slice(b"&quot;"),
            b'\'' => out.extend_from_slice(b"&#39;"),
            _ => out.push(c),
        }
    }
    own(out)
}

/// The five entities of escape_html back to their bytes; any other & as it is.
pub fn string_unescape_html(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.is_empty() {
        return str_from(&src);
    }
    const ENTITIES: [(&[u8], u8); 5] = [(b"&lt;", b'<'), (b"&gt;", b'>'), (b"&amp;", b'&'), (b"&quot;", b'"'), (b"&#39;", b'\'')];
    let mut out = Vec::with_capacity(src.len());
    let mut off = 0;
    'scan: while off < src.len() {
        if src[off] == b'&' {
            for &(e, c) in &ENTITIES {
                if src[off..].starts_with(e) {
                    out.push(c);
                    off += e.len();
                    continue 'scan;
                }
            }
        }
        out.push(src[off]);
        off += 1;
    }
    own(out)
}

// ---- base64 ------------------------------------------------------------------------------------------------------------

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len().div_ceil(3) * 4);
    for c in src.chunks(3) {
        let b0 = u32::from(c[0]);
        let b1 = c.get(1).map_or(0, |&b| u32::from(b));
        let b2 = c.get(2).map_or(0, |&b| u32::from(b));
        let triple = (b0 << 16) | (b1 << 8) | b2;
        let sym = |shift: u32| BASE64[usize::try_from((triple >> shift) & 0x3F).expect("six bits")];
        out.push(sym(18));
        out.push(sym(12));
        out.push(if c.len() > 1 { sym(6) } else { b'=' });
        out.push(if c.len() > 2 { sym(0) } else { b'=' });
    }
    out
}

fn base64_val(c: u8) -> u8 {
    match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => 255,
    }
}

/// Each group of four symbols as its bytes; a group whose first two are not base64 ends the text, and a byte that
/// lacks its symbols at the end of a group is left out.
fn from_base64(src: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(src.len() / 4 * 3);
    let mut i = 0;
    while i + 3 < src.len() {
        let c0 = base64_val(src[i]);
        let c1 = base64_val(src[i + 1]);
        let c2 = base64_val(src[i + 2]);
        let c3 = base64_val(src[i + 3]);
        if c0 == 255 || c1 == 255 {
            break;
        }
        out.push((c0 << 2) | (c1 >> 4));
        if c2 != 255 {
            out.push(((c1 & 0x0F) << 4) | (c2 >> 2));
        }
        if c3 != 255 {
            out.push(((c2 & 0x03) << 6) | c3);
        }
        i += 4;
    }
    out
}

pub fn string_to_base64(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    own(to_base64(&s.slice()))
}

pub fn string_from_base64(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    own(from_base64(&s.slice()))
}

// ---- binary and Morse --------------------------------------------------------------------------------------------------

/// Each byte as eight binary digits, the bytes separated by one space.
pub fn string_to_binary(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let groups: Vec<Vec<u8>> =
        src.iter().map(|&b| (0..8).rev().map(|bit| if (b >> bit) & 1 == 1 { b'1' } else { b'0' }).collect()).collect();
    own(groups.join(&b' '))
}

/// Each group of eight binary digits (spaces between groups skipped) as its byte; a group that is short or holds
/// another digit ends the text.
pub fn string_from_binary(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::new();
    let mut i = 0;
    while i < src.len() {
        while i < src.len() && src[i] == b' ' {
            i += 1;
        }
        if i >= src.len() || i + 8 > src.len() {
            break;
        }
        let mut byte = 0u8;
        let mut valid = true;
        for bit in 0..8 {
            match src[i + bit] {
                b'1' => byte |= 1 << (7 - bit),
                b'0' => {}
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            break;
        }
        out.push(byte);
        i += 8;
    }
    own(out)
}

const MORSE_LETTERS: [&[u8]; 26] = [
    b".-", b"-...", b"-.-.", b"-..", b".", b"..-.", b"--.", b"....", b"..", b".---", b"-.-", b".-..", b"--", b"-.", b"---",
    b".--.", b"--.-", b".-.", b"...", b"-", b"..-", b"...-", b".--", b"-..-", b"-.--", b"--..",
];
const MORSE_DIGITS: [&[u8]; 10] = [b"-----", b".----", b"..---", b"...--", b"....-", b".....", b"-....", b"--...", b"---..", b"----."];

/// ASCII letters and digits in Morse, separated by one space, each space of the text as " / "; other bytes dropped.
pub fn string_to_morse(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let mut out = Vec::new();
    let mut first = true;
    for &c in src.iter() {
        if c == b' ' {
            out.extend_from_slice(b" / ");
            first = true;
            continue;
        }
        let code = match c {
            b'a'..=b'z' => Some(MORSE_LETTERS[usize::from(c - b'a')]),
            b'A'..=b'Z' => Some(MORSE_LETTERS[usize::from(c - b'A')]),
            b'0'..=b'9' => Some(MORSE_DIGITS[usize::from(c - b'0')]),
            _ => None,
        };
        if let Some(m) = code {
            if !first {
                out.push(b' ');
            }
            out.extend_from_slice(m);
            first = false;
        }
    }
    own(out)
}

// ---- quote and CSV -----------------------------------------------------------------------------------------------------

/// The string between two quote bytes: the first byte of the quote text read as a C string (NUL for the empty text).
pub fn string_quote(h: Option<&StzString>, u8: &[u8]) -> Option<StzString> {
    let s = h?;
    let q = u8.first().copied().unwrap_or(0);
    own([&[q][..], &s.slice()[..], &[q][..]].concat())
}

/// The string without one pair of matching outer quotes (" ' or `).
pub fn string_unquote(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if src.len() >= 2 {
        let (first, last) = (src[0], src[src.len() - 1]);
        if first == last && matches!(first, b'"' | b'\'' | b'`') {
            return own(src[1..src.len() - 1].to_vec());
        }
    }
    own(src.to_vec())
}

/// The string as one CSV field: quoted, its quotes doubled, when it holds a comma, a quote, a line feed or a carriage
/// return.
pub fn string_to_csv_field(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    if !src.iter().any(|&c| matches!(c, b',' | b'"' | b'\n' | b'\r')) {
        return own(src.to_vec());
    }
    let mut out = Vec::with_capacity(src.len() + 2);
    out.push(b'"');
    for &c in src.iter() {
        if c == b'"' {
            out.extend_from_slice(b"\"\"");
        } else {
            out.push(c);
        }
    }
    out.push(b'"');
    own(out)
}

// ---- ciphers -----------------------------------------------------------------------------------------------------------

fn shift_letter(c: u8, base: u8, by: u8) -> u8 {
    base + (c - base + by) % 26
}

/// Each ASCII letter moved `shift` places along its alphabet (wrapping, either way).
pub fn string_caesar(h: Option<&StzString>, shift: i32) -> Option<StzString> {
    let s = h?;
    let n = u8::try_from(shift.rem_euclid(26)).expect("0 to 25");
    let out = s
        .slice()
        .iter()
        .map(|&c| match c {
            b'a'..=b'z' => shift_letter(c, b'a', n),
            b'A'..=b'Z' => shift_letter(c, b'A', n),
            _ => c,
        })
        .collect();
    own(out)
}

/// Each byte XOR the low byte of `key`.
pub fn string_xor_cipher(h: Option<&StzString>, key: i32) -> Option<StzString> {
    let s = h?;
    let k = u8::try_from(key & 0xFF).expect("masked to a byte");
    own(s.slice().iter().map(|&c| c ^ k).collect())
}

fn xor_key(src: &[u8], key: &[u8]) -> Vec<u8> {
    src.iter().zip(key.iter().cycle()).map(|(&c, &k)| c ^ k).collect()
}

/// Each byte XOR the key's bytes in turn; None for the empty key.
pub fn string_xor_cipher_key(h: Option<&StzString>, u8: &[u8]) -> Option<StzString> {
    let s = h?;
    if c_len(u8) < 1 {
        return None;
    }
    own(xor_key(&s.slice(), u8))
}

/// xor_cipher_key, then base64.
pub fn string_xor_encrypt_b64(h: Option<&StzString>, u8: &[u8]) -> Option<StzString> {
    let s = h?;
    if c_len(u8) < 1 {
        return None;
    }
    own(to_base64(&xor_key(&s.slice(), u8)))
}

/// The base64 decoded, then xor_cipher_key.
pub fn string_xor_decrypt_b64(h: Option<&StzString>, u8: &[u8]) -> Option<StzString> {
    let s = h?;
    let raw = from_base64(&s.slice());
    if c_len(u8) < 1 {
        return None;
    }
    own(xor_key(&raw, u8))
}

/// The Shannon entropy of the bytes in bits per byte, times 100, truncated; 0 for the empty text.
pub fn string_entropy(h: Option<&StzString>) -> i32 {
    let Some(s) = h else { return 0 };
    let src = s.slice();
    if src.is_empty() {
        return 0;
    }
    let mut freq = [0u32; 256];
    for &c in src.iter() {
        freq[usize::from(c)] += 1;
    }
    // exact below 2^53 bytes, as Zig's @floatFromInt
    let len_f = src.len() as f64;
    let mut entropy_x1000: i64 = 0;
    for &f in freq.iter().filter(|&&f| f > 0) {
        let p = f64::from(f) / len_f;
        // Zig's @intFromFloat truncates toward zero
        entropy_x1000 -= stz_seam::exact_i64((p * p.log2() * 1000.0).trunc()).expect("a term of at most 8,000");
    }
    i32::try_from(entropy_x1000 / 10).expect("an entropy of at most 800")
}

/// Each ASCII letter moved by the key's letters in turn (a key byte that is no letter leaves its letter as it is);
/// None for the empty key.
pub fn string_vigenere_encrypt(h: Option<&StzString>, u8: &[u8]) -> Option<StzString> {
    let s = h?;
    if c_len(u8) < 1 {
        return None;
    }
    let key = u8;
    let mut ki = 0;
    let mut out = Vec::new();
    for &c in s.slice().iter() {
        let base = match c {
            b'a'..=b'z' => b'a',
            b'A'..=b'Z' => b'A',
            _ => {
                out.push(c);
                continue;
            }
        };
        let k = key[ki % key.len()].to_ascii_lowercase();
        out.push(if k.is_ascii_lowercase() { shift_letter(c, base, k - b'a') } else { c });
        ki += 1;
    }
    own(out)
}

/// Each ASCII letter as its mirror in the alphabet (a to z).
pub fn string_atbash(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    let out = s
        .slice()
        .iter()
        .map(|&c| match c {
            b'a'..=b'z' => b'z' - (c - b'a'),
            b'A'..=b'Z' => b'Z' - (c - b'A'),
            _ => c,
        })
        .collect();
    own(out)
}

/// Each printable ASCII byte (33 to 126) moved 47 places among them.
pub fn string_rot47(h: Option<&StzString>) -> Option<StzString> {
    let s = h?;
    own(s.slice().iter().map(|&c| if (33..=126).contains(&c) { 33 + (c - 33 + 47) % 94 } else { c }).collect())
}

/// The rail fence cipher on `rails` rails: the bytes of each rail in turn; the text as it is below 2 rails.
pub fn string_zigzag(h: Option<&StzString>, rails: i32) -> Option<StzString> {
    let s = h?;
    let src = s.slice();
    let n = match usize::try_from(rails) {
        Ok(n) if n >= 2 => n,
        _ => return own(src.to_vec()),
    };
    let cycle = 2 * (n - 1);
    // the rail of byte i is below i, so a rail at or past the length holds nothing
    let mut by_rail: Vec<Vec<u8>> = vec![Vec::new(); n.min(src.len())];
    for (i, &c) in src.iter().enumerate() {
        let pos = i % cycle;
        let r = if pos < n { pos } else { cycle - pos };
        by_rail[r].push(c);
    }
    own(by_rail.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &str) -> StzString {
        StzString::from_vec(t.as_bytes().to_vec())
    }

    fn text(r: Option<StzString>) -> String {
        String::from_utf8(r.expect("an answer").to_vec()).expect("UTF-8")
    }

    fn hx(d: &[u8]) -> String {
        String::from_utf8(hex_lower(d)).expect("hex")
    }

    // the cases of encode.zig's own tests
    #[test]
    fn encode_zig_cases() {
        assert_eq!(text(string_url_encode(Some(&s("hello world!")))), "hello%20world%21");
        assert_eq!(text(string_url_decode(Some(&s("hello%20world%21")))), "hello world!");
        assert_eq!(text(string_encode_hex(Some(&s("AB")))), "4142");
        assert_eq!(text(string_decode_hex(Some(&s("4142")))), "AB");
        assert_eq!(text(string_to_hex(Some(&s("Hi")))), "4869");
        assert_eq!(text(string_to_base64(Some(&s("Hello")))), "SGVsbG8=");
        assert_eq!(text(string_from_base64(Some(&s("SGVsbG8=")))), "Hello");
        assert_eq!(text(string_to_binary(Some(&s("A")))), "01000001");
        assert_eq!(text(string_from_binary(Some(&s("01000001")))), "A");
        assert_eq!(text(string_escape_html(Some(&s("<b>A&B</b>")))), "&lt;b&gt;A&amp;B&lt;/b&gt;");
        assert_eq!(text(string_unescape_html(Some(&s("&lt;b&gt;A&amp;B&lt;/b&gt;")))), "<b>A&B</b>");
        assert_eq!(text(string_to_morse(Some(&s("SOS")))), "... --- ...");
        assert_eq!(text(string_caesar(Some(&s("abc")), 3)), "def");
        assert_eq!(text(string_atbash(Some(&s("abc")))), "zyx");
        assert_eq!(text(string_rot47(Some(&StzString::from_vec(string_rot47(Some(&s("Hello!"))).unwrap().to_vec())))), "Hello!");
        assert_eq!(text(string_vigenere_encrypt(Some(&s("hello")), b"key")), "rijvs");
        assert_eq!(text(string_zigzag(Some(&s("HELLO")), 3)), "HOELL");
        assert_eq!(text(string_quote(Some(&s("hello")), b"\"")), "\"hello\"");
        assert_eq!(text(string_unquote(Some(&s("\"hello\"")))), "hello");
        assert_eq!(text(string_to_csv_field(Some(&s("a,b")))), "\"a,b\"");
        assert_eq!(text(string_sha256(Some(&s("hello")))), "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824");
        assert_eq!(text(string_md5(Some(&s("hello")))), "5d41402abc4b2a76b9719d911017c592");
        assert!(string_entropy(Some(&s("abcdef"))) > 0);
        assert!(string_hash(Some(&s("test"))) != 0.0);
    }

    // digests Zig 0.15.2's std.crypto computed for the same inputs (bytes i % 251 for the lengths)
    #[test]
    fn digests_match_zig_std() {
        let cases: [(&[u8], &str, &str, &str); 3] = [
            (b"", "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", "d41d8cd98f00b204e9800998ecf8427e"),
            (b"abc", "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad", "900150983cd24fb0d6963f7d28e17f72"),
            (b"hello", "ea8f163db38682925e4491c5e58d4bb3506ef8c14eb78a86e908c5624a67200f", "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824", "5d41402abc4b2a76b9719d911017c592"),
        ];
        for (input, b3, s2, m5) in cases {
            assert_eq!(hx(&blake3(input)), b3);
            assert_eq!(hx(&sha256(input)), s2);
            assert_eq!(hx(&md5(input)), m5);
        }
        let buf: Vec<u8> = (0..10_000u32).map(|i| u8::try_from(i % 251).unwrap()).collect();
        let by_length: [(usize, &str, &str, &str); 15] = [
            (55, "d04ec5f6f5e7daf5ced7a1671fbe912580a56576c8bf6a2ed4b80e35548f9c13", "463eb28e72f82e0a96c0a4cc53690c571281131f672aa229e0d45ae59b598b59", "6912ee65fff2d9f9ce2508cddf8bcda0"),
            (56, "60f238116f2936698a88cda03d8df79d7431249373b048ee7a063849fe6e9742", "da2ae4d6b36748f2a318f23e7ab1dfdf45acdc9d049bd80e59de82a60895f562", "51fdd1acda72405dfdfa03fcb85896d7"),
            (63, "e9bc37a594daad83be9470df7f7b3798297c3d834ce80ba85d6e207627b7db7b", "29af2686fd53374a36b0846694cc342177e428d1647515f078784d69cdb9e488", "48a6295221902e8e0938f773a7185e72"),
            (64, "4eed7141ea4a5cd4b788606bd23f46e212af9cacebacdc7d1f4c6dc7f2511b98", "fdeab9acf3710362bd2658cdc9a29e8f9c757fcf9811603a8c447cd1d9151108", "b2d3f56bc197fd985d5965079b5e7148"),
            (65, "de1e5fa0be70df6d2be8fffd0e99ceaa8eb6e8c93a63f2d8d1c30ecb6b263dee", "4bfd2c8b6f1eec7a2afeb48b934ee4b2694182027e6d0fc075074f2fabb31781", "8bd7053801c768420faf816fadba971c"),
            (1023, "10108970eeda3eb932baac1428c7a2163b0e924c9a9e25b35bba72b28f70bd11", "1c5e88a585b61754df6137d66632a7348557a88358afc401b0a0a4fc427104a9", "7437d7a881387db7c41cf6930ab5e35d"),
            (1024, "42214739f095a406f3fc83deb889744ac00df831c10daa55189b5d121c855af7", "2bce1ba628720664be4b9fdd77aae0678e5f0f3f02fc6ff641ec879094f6a404", "9ee0a0e0c0bc0f1ff29d663d1fdf0743"),
            (1025, "d00278ae47eb27b34faecf67b4fe263f82d5412916c1ffd97c8cb7fb814b8444", "bc0b6b10b89b9487a12fda2a8cc13194e7091c217aabf8b92846274026f4bcd0", "3f3789452b88cb32b8cbfbafe715e29a"),
            (2048, "e776b6028c7cd22a4d0ba182a8bf62205d2ef576467e838ed6f2529b85fba24a", "b2a8170614e23194ae2951423d601987f518ce2f11205d7b0b708080103b9f76", "1544ef7a46131a30cf328f55979db73d"),
            (2049, "5f4d72f40d7a5f82b15ca2b2e44b1de3c2ef86c426c95c1af0b6879522563030", "26e1e2808e3a6cf967ca03f6749a063c5ed55f92f5874653a1faabed78346f00", "cb7fabac9ac9fd2cb4e79a6d12c8308e"),
            (3072, "b98cb0ff3623be03326b373de6b9095218513e64f1ee2edd2525c7ad1e5cffd2", "5f24b2f16026ec7d0450a5a08283d3cfd47302fe859f579ed79fe7d2663b73f9", "9fbab1246f634b8947f77fcc0f880856"),
            (3073, "7124b49501012f81cc7f11ca069ec9226cecb8a2c850cfe644e327d22d3e1cd3", "b870cdfe188c14fbfc31a1be12cd7e83b63551fff30f847fa275d5d4ac409471", "fabbea69ebd535c3079f3f24afd6dc5c"),
            (4096, "015094013f57a5277b59d8475c0501042c0b642e531b0a1c8f58d2163229e969", "d67c656e01756650d77717b0839985a056ec28ffe174601d690fc407a2ceffca", "a0c16616c91907bd14e999986cf822d5"),
            (5000, "ee78d92070de3df1c57c37002abf0a6b1a6589acdeef4d8ffac7cf3d9e8f2836", "69dbee893909fa17d1be397e0c07691336fe42049c29d403467d3d4a1fc3b5a1", "046b3239eaade30920069f171518d956"),
            (10000, "5f81f9e4ab67627b6b036d5d4e3bc40d9d3daa6fcc2b6dd07ab2bbf0a877da54", "0cd0bf930677960951dda8588edcb6b293c0c3b26ef3ba72cddff4ddfc6822c7", "bbf1c77538f97ceeb1e03126edaa3594"),
        ];
        for (n, b3, s2, m5) in by_length {
            assert_eq!(hx(&blake3(&buf[..n])), b3, "blake3 of {n} bytes");
            assert_eq!(hx(&sha256(&buf[..n])), s2, "sha256 of {n} bytes");
            assert_eq!(hx(&md5(&buf[..n])), m5, "md5 of {n} bytes");
        }
        assert_eq!(hx(&hmac_sha256(b"what do ya want for nothing?", b"Jefe")), "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert_eq!(hx(&hmac_sha256(b"hello", &buf[..100])), "bd4309d7c1f80fda895d7068d21a5077d61daedbb3ccd12e55fcb7b58feb4ab8");
        assert_eq!(hx(&hmac_sha256(b"", b"k")), "8bb990c40a7d61cb97597a942125025be50ac8beb74436e3735b98893a7f6620");
    }
}
