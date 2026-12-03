//! Argon2 (RFC 9106, version 0x13) and its PHC strings, ported from the Zig standard library the engine was built
//! with (std/crypto/argon2.zig and phc_encoding.zig, Zig 0.15.2), with BLAKE2b (RFC 7693) written here: Mbed TLS has
//! neither.
//!
//! Hashing makes Argon2id with OWASP's parameters (m = 19456 KiB, t = 2, p = 1) and a 32-byte random salt; verifying
//! takes the variant and parameters the string names, as Zig's strVerify does -- argon2d, argon2i and argon2id -- and
//! reads the string with the same rules, so a string Zig refused is refused here and one it read is read the same.
//! Lanes are computed one after another; Zig ran them on threads, which gives the same answer.

use crate::codec;

// ---- BLAKE2b ------------------------------------------------------------------------------------------------------------

const IV: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];

const SIGMA: [[usize; 16]; 12] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
];

/// BLAKE2b, unkeyed, with an output of 1 to 64 bytes.
pub struct Blake2b {
    h: [u64; 8],
    t: u128,
    buf: [u8; 128],
    buf_len: usize,
    out_len: usize,
}

impl Blake2b {
    pub fn new(out_len: usize) -> Blake2b {
        let mut h = IV;
        h[0] ^= 0x0101_0000 ^ u64::try_from(out_len).unwrap_or(64);
        Blake2b { h, t: 0, buf: [0; 128], buf_len: 0, out_len }
    }

    fn compress(&mut self, last: bool) {
        let mut m = [0u64; 16];
        for (i, w) in m.iter_mut().enumerate() {
            let mut b = [0u8; 8];
            b.copy_from_slice(&self.buf[i * 8..i * 8 + 8]);
            *w = u64::from_le_bytes(b);
        }
        let mut v = [0u64; 16];
        v[..8].copy_from_slice(&self.h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= u64::try_from(self.t & 0xFFFF_FFFF_FFFF_FFFF).unwrap_or(0);
        v[13] ^= u64::try_from(self.t >> 64).unwrap_or(0);
        if last {
            v[14] = !v[14];
        }
        for s in &SIGMA {
            g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            self.h[i] ^= v[i] ^ v[i + 8];
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.buf_len == 128 {
                self.t += 128;
                self.compress(false);
                self.buf_len = 0;
            }
            let n = (128 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + n].copy_from_slice(&data[..n]);
            self.buf_len += n;
            data = &data[n..];
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.t += u128::try_from(self.buf_len).unwrap_or(0);
        self.buf[self.buf_len..].fill(0);
        self.compress(true);
        let mut out = Vec::with_capacity(64);
        for w in &self.h {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.truncate(self.out_len);
        out
    }
}

fn g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = v[c].wrapping_add(v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

fn blake2b(out_len: usize, parts: &[&[u8]]) -> Vec<u8> {
    let mut h = Blake2b::new(out_len);
    for p in parts {
        h.update(p);
    }
    h.finish()
}

// ---- Argon2 -------------------------------------------------------------------------------------------------------------

const VERSION: u32 = 0x13;
const SYNC_POINTS: u32 = 4;
const MAX_INT: u64 = 0xffff_ffff;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Argon2d,
    Argon2i,
    Argon2id,
}

impl Mode {
    /// The variant's number in the hash's parameters (RFC 9106 3.2: 0 d, 1 i, 2 id).
    fn id(self) -> u32 {
        match self {
            Mode::Argon2d => 0,
            Mode::Argon2i => 1,
            Mode::Argon2id => 2,
        }
    }
}

/// Why a derivation could not run: Zig's WeakParameters, OutputTooLong and OutOfMemory are all "not a usable hash"
/// to the bridge.
pub struct KdfError;

type Block = [u64; 128];

/// argon2.zig's blake2bLong: H' of RFC 9106.
fn blake2b_long(out: &mut [u8], input: &[u8]) {
    let outlen = u32::try_from(out.len()).unwrap_or(u32::MAX).to_le_bytes();
    if out.len() <= 64 {
        let h = blake2b(out.len(), &[&outlen, input]);
        out.copy_from_slice(&h);
        return;
    }
    let mut v = blake2b(64, &[&outlen, input]);
    out[..32].copy_from_slice(&v[..32]);
    let mut off = 32;
    while out.len() - off > 64 {
        v = blake2b(64, &[&v]);
        out[off..off + 32].copy_from_slice(&v[..32]);
        off += 32;
    }
    let rest = out.len() - off;
    v = blake2b(rest, &[&v]);
    out[off..].copy_from_slice(&v[..rest]);
}

fn f_bla_mka(x: u64, y: u64) -> u64 {
    let xy = (x & 0xFFFF_FFFF) * (y & 0xFFFF_FFFF);
    x.wrapping_add(y).wrapping_add(xy.wrapping_mul(2))
}

fn blamka(x: &mut [u64; 16]) {
    const R: [(usize, usize, usize, usize); 8] =
        [(0, 4, 8, 12), (1, 5, 9, 13), (2, 6, 10, 14), (3, 7, 11, 15), (0, 5, 10, 15), (1, 6, 11, 12), (2, 7, 8, 13), (3, 4, 9, 14)];
    for (a, b, c, d) in R {
        x[a] = f_bla_mka(x[a], x[b]);
        x[d] = (x[d] ^ x[a]).rotate_right(32);
        x[c] = f_bla_mka(x[c], x[d]);
        x[b] = (x[b] ^ x[c]).rotate_right(24);
        x[a] = f_bla_mka(x[a], x[b]);
        x[d] = (x[d] ^ x[a]).rotate_right(16);
        x[c] = f_bla_mka(x[c], x[d]);
        x[b] = (x[b] ^ x[c]).rotate_right(63);
    }
}

/// The compression G of RFC 9106: out = in1 ^ in2 ^ P(in1 ^ in2), or out ^= that when `xor`.
fn process_block(out: &mut Block, in1: &Block, in2: &Block, xor: bool) {
    let mut t = [0u64; 128];
    for i in 0..128 {
        t[i] = in1[i] ^ in2[i];
    }
    for i in (0..128).step_by(16) {
        let mut row = [0u64; 16];
        row.copy_from_slice(&t[i..i + 16]);
        blamka(&mut row);
        t[i..i + 16].copy_from_slice(&row);
    }
    for i in (0..16).step_by(2) {
        let mut col = [0u64; 16];
        for j in (0..16).step_by(2) {
            col[j] = t[j * 8 + i];
            col[j + 1] = t[j * 8 + i + 1];
        }
        blamka(&mut col);
        for j in (0..16).step_by(2) {
            t[j * 8 + i] = col[j];
            t[j * 8 + i + 1] = col[j + 1];
        }
    }
    for j in 0..128 {
        let v = in1[j] ^ in2[j] ^ t[j];
        if xor {
            out[j] ^= v;
        } else {
            out[j] = v;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn index_alpha(rand: u64, lanes: u32, segments: u32, threads: u32, n: u32, slice: u32, lane: u32, index: u32) -> u32 {
    let mut ref_lane = u32::try_from(rand >> 32).unwrap_or(0) % threads;
    if n == 0 && slice == 0 {
        ref_lane = lane;
    }
    let mut m = 3 * segments;
    let mut s = ((slice + 1) % SYNC_POINTS) * segments;
    if lane == ref_lane {
        m += index;
    }
    if n == 0 {
        m = slice * segments;
        s = 0;
        if slice == 0 || lane == ref_lane {
            m += index;
        }
    }
    if index == 0 || lane == ref_lane {
        m -= 1;
    }
    let mut p = rand & 0xFFFF_FFFF;
    p = (p * p) >> 32;
    p = (p * u64::from(m)) >> 32;
    let off = (u64::from(s) + u64::from(m) - (p + 1)) % u64::from(lanes);
    ref_lane * lanes + u32::try_from(off).unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
fn process_segment(blocks: &mut [Block], passes: u32, memory: u32, threads: u32, mode: Mode, lanes: u32, segments: u32, n: u32, slice: u32, lane: u32) {
    let mut addresses: Block = [0; 128];
    let mut input: Block = [0; 128];
    let zero: Block = [0; 128];
    let data_independent = mode == Mode::Argon2i || (mode == Mode::Argon2id && n == 0 && slice < SYNC_POINTS / 2);
    if data_independent {
        input[0] = u64::from(n);
        input[1] = u64::from(lane);
        input[2] = u64::from(slice);
        input[3] = u64::from(memory);
        input[4] = u64::from(passes);
        input[5] = u64::from(mode.id());
    }
    let mut index: u32 = 0;
    if n == 0 && slice == 0 {
        index = 2;
        if mode == Mode::Argon2i || mode == Mode::Argon2id {
            input[6] += 1;
            let mut a: Block = [0; 128];
            process_block(&mut a, &input, &zero, false);
            let a1 = a;
            process_block(&mut addresses, &a1, &zero, false);
        }
    }
    let mut offset = lane * lanes + slice * segments + index;
    while index < segments {
        let mut prev = offset.wrapping_sub(1);
        if index == 0 && slice == 0 {
            prev = prev.wrapping_add(lanes);
        }
        let random = if data_independent {
            if index % 128 == 0 {
                input[6] += 1;
                let mut a: Block = [0; 128];
                process_block(&mut a, &input, &zero, false);
                let a1 = a;
                process_block(&mut addresses, &a1, &zero, false);
            }
            addresses[usize::try_from(index % 128).unwrap_or(0)]
        } else {
            blocks[usize::try_from(prev).unwrap_or(0)][0]
        };
        let new_offset = index_alpha(random, lanes, segments, threads, n, slice, lane, index);
        let (o, p, r) = (to_usize(offset), to_usize(prev), to_usize(new_offset));
        let in1 = blocks[p];
        let in2 = blocks[r];
        process_block(&mut blocks[o], &in1, &in2, true);
        index += 1;
        offset += 1;
    }
}

fn to_usize(x: u32) -> usize {
    usize::try_from(x).unwrap_or(usize::MAX)
}

/// Derives `out` from the password and salt (argon2.zig's kdf), with no secret and no associated data.
pub fn kdf(out: &mut [u8], password: &[u8], salt: &[u8], t: u32, m: u32, p: u32, mode: Mode) -> Result<(), KdfError> {
    if out.len() < 4 || u64::try_from(out.len()).unwrap_or(u64::MAX) > MAX_INT {
        return Err(KdfError);
    }
    if u64::try_from(password.len()).unwrap_or(u64::MAX) > MAX_INT {
        return Err(KdfError);
    }
    if salt.len() < 8 || u64::try_from(salt.len()).unwrap_or(u64::MAX) > MAX_INT {
        return Err(KdfError);
    }
    if t < 1 || p < 1 || m / 8 < p {
        return Err(KdfError);
    }
    let len32 = |n: usize| u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes();
    let mut params = Vec::with_capacity(24);
    params.extend_from_slice(&p.to_le_bytes());
    params.extend_from_slice(&len32(out.len()));
    params.extend_from_slice(&m.to_le_bytes());
    params.extend_from_slice(&t.to_le_bytes());
    params.extend_from_slice(&VERSION.to_le_bytes());
    params.extend_from_slice(&mode.id().to_le_bytes());
    let h = blake2b(
        64,
        &[&params, &len32(password.len()), password, &len32(salt.len()), salt, &len32(0), &len32(0)],
    );
    let mut h0 = [0u8; 72];
    h0[..64].copy_from_slice(&h);

    let memory = (m / (SYNC_POINTS * p) * (SYNC_POINTS * p)).max(2 * SYNC_POINTS * p);
    let mut blocks: Vec<Block> = Vec::new();
    blocks.try_reserve_exact(to_usize(memory)).map_err(|_| KdfError)?;
    blocks.resize(to_usize(memory), [0; 128]);

    let lanes = memory / p;
    let segments = lanes / SYNC_POINTS;
    let mut block0 = [0u8; 1024];
    for lane in 0..p {
        let j = to_usize(lane * lanes);
        h0[68..72].copy_from_slice(&lane.to_le_bytes());
        for i in 0..2u32 {
            h0[64..68].copy_from_slice(&i.to_le_bytes());
            blake2b_long(&mut block0, &h0);
            for (k, w) in blocks[j + to_usize(i)].iter_mut().enumerate() {
                let mut b = [0u8; 8];
                b.copy_from_slice(&block0[k * 8..k * 8 + 8]);
                *w = u64::from_le_bytes(b);
            }
        }
    }
    for n in 0..t {
        for slice in 0..SYNC_POINTS {
            for lane in 0..p {
                process_segment(&mut blocks, t, memory, p, mode, lanes, segments, n, slice, lane);
            }
        }
    }
    let last = to_usize(memory - 1);
    for lane in 0..p - 1 {
        let b = blocks[to_usize(lane * lanes + lanes - 1)];
        for (k, v) in b.iter().enumerate() {
            blocks[last][k] ^= v;
        }
    }
    let mut fin = [0u8; 1024];
    for (k, v) in blocks[last].iter().enumerate() {
        fin[k * 8..k * 8 + 8].copy_from_slice(&v.to_le_bytes());
    }
    blake2b_long(out, &fin);
    Ok(())
}

// ---- PHC strings --------------------------------------------------------------------------------------------------------

/// std.fmt.parseUnsigned(T, s, 10) with T's largest value `max`: digits, with '_' between them.
fn parse_unsigned(s: &[u8], max: u64) -> Option<u64> {
    if s.is_empty() || s[0] == b'_' || s[s.len() - 1] == b'_' {
        return None;
    }
    let mut acc: u64 = 0;
    for &c in s {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        acc = acc.checked_mul(10)?.checked_add(u64::from(c - b'0'))?;
        if acc > max {
            return None;
        }
    }
    Some(acc)
}

fn kv_split(s: &[u8]) -> Option<(&[u8], &[u8])> {
    let mut it = s.split(|c| *c == b'=');
    let key = it.next()?;
    let value = it.next()?;
    Some((key, value))
}

/// A BinValue(64): a base64 field (standard alphabet, unpadded) of at most 64 bytes.
fn bin_value(s: &[u8]) -> Option<Vec<u8>> {
    if s.len() % 4 == 1 {
        return None;
    }
    let size = s.len() / 4 * 3 + (s.len() % 4) * 3 / 4;
    if size > 64 {
        return None;
    }
    codec::std_nopad_decode(s)
}

#[derive(Default)]
struct HashResult<'a> {
    alg_id: &'a [u8],
    alg_version: Option<u64>,
    m: u64,
    t: u64,
    p: u64,
    salt: Vec<u8>,
    hash: Vec<u8>,
}

/// phc_encoding.zig's deserialize for argon2's HashResult; None is its InvalidEncoding (or NoSpaceLeft).
fn deserialize(s: &[u8]) -> Option<HashResult<'_>> {
    let mut out = HashResult::default();
    let mut it = s.split(|c| *c == b'$');
    let mut set_fields = 0usize;
    'once: {
        if !it.next()?.is_empty() {
            return None;
        }
        out.alg_id = it.next()?;
        set_fields += 1;
        let Some(mut field) = it.next() else { break 'once };
        if let Some((k, v)) = kv_split(field) {
            if k == b"v" {
                out.alg_version = Some(parse_unsigned(v, u64::from(u32::MAX))?);
                set_fields += 1;
                match it.next() {
                    Some(f) => field = f,
                    None => break 'once,
                }
            }
        }
        let mut has_params = false;
        for param in field.split(|c| *c == b',') {
            let Some((key, value)) = kv_split(param) else { break };
            match key {
                // alg_id is a slice field: the value replaces it
                b"alg_id" => out.alg_id = value,
                // alg_version is an optional field: Zig's deserialize stops the host on it; read as no encoding here
                b"alg_version" => return None,
                b"m" => out.m = parse_unsigned(value, u64::from(u32::MAX))?,
                b"t" => out.t = parse_unsigned(value, u64::from(u32::MAX))?,
                b"p" => out.p = parse_unsigned(value, 0xFF_FFFF)?,
                b"salt" => out.salt = bin_value(value)?,
                b"hash" => out.hash = bin_value(value)?,
                _ => return None,
            }
            set_fields += 1;
            has_params = true;
        }
        if has_params {
            match it.next() {
                Some(f) => field = f,
                None => break 'once,
            }
        }
        out.salt = bin_value(field)?;
        set_fields += 1;
        let Some(field) = it.next() else { break 'once };
        out.hash = bin_value(field)?;
        set_fields += 1;
    }
    // alg_id, m, t, p, salt and hash have no default
    if set_fields < 6 {
        return None;
    }
    Some(out)
}

/// strVerify: 1 the password matches, 0 it does not or the variant is unknown, -1 the string is not usable.
pub fn str_verify(phc: &[u8], pw: &[u8]) -> i32 {
    let Some(h) = deserialize(phc) else { return -1 };
    let mode = match h.alg_id {
        b"argon2d" => Mode::Argon2d,
        b"argon2i" => Mode::Argon2i,
        b"argon2id" => Mode::Argon2id,
        _ => return 0,
    };
    if let Some(v) = h.alg_version {
        if v != u64::from(VERSION) {
            return -1;
        }
    }
    let (Ok(t), Ok(m), Ok(p)) = (u32::try_from(h.t), u32::try_from(h.m), u32::try_from(h.p)) else { return -1 };
    let mut out = vec![0u8; h.hash.len()];
    if kdf(&mut out, pw, &h.salt, t, m, p, mode).is_err() {
        return -1;
    }
    if crate::crypto::const_equal(&out, &h.hash) == 1 { 1 } else { 0 }
}

/// strHash with Argon2id, m = 19456, t = 2, p = 1 and a 32-byte random salt: the PHC string.
pub fn str_hash(pw: &[u8]) -> Option<String> {
    let salt = crate::mbed::random_bytes(32)?;
    let mut hash = [0u8; 32];
    kdf(&mut hash, pw, &salt, 2, 19456, 1, Mode::Argon2id).ok()?;
    Some(format!(
        "$argon2id$v=19$m=19456,t=2,p=1${}${}",
        codec::std_nopad_encode(&salt),
        codec::std_nopad_encode(&hash)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blake2b_and_argon2_meet_the_published_vectors() {
        // RFC 7693 appendix A: BLAKE2b-512("abc")
        let h = blake2b(64, &[b"abc"]);
        assert_eq!(codec::hex(&h)[..16], *b"ba80a53f981c4d0d");
        // phc-winner-argon2 src/test.c, version 0x13
        assert_eq!(str_verify(b"$argon2id$v=19$m=256,t=2,p=1$c29tZXNhbHQ$nf65EOgLrQMR/uIPnA4rEsF5h7TKyQwu9U1bMCHGi/4", b"password"), 1);
        assert_eq!(str_verify(b"$argon2i$v=19$m=256,t=2,p=1$c29tZXNhbHQ$iekCn0Y3spW+sCcFanM2xBT63UP2sghkUoHLIUpWRS8", b"password"), 1);
        assert_eq!(str_verify(b"$argon2id$v=19$m=256,t=2,p=1$c29tZXNhbHQ$nf65EOgLrQMR/uIPnA4rEsF5h7TKyQwu9U1bMCHGi/4", b"passwore"), 0);
        assert_eq!(str_verify(b"salt:hash", b"x"), -1);
    }
}
