//! SHA-256 (FIPS 180-4) and PBKDF2-HMAC-SHA256 (RFC 8018), one copy for the engine's Rust groups
//! (SHA256-SHARED-01): crypto derives password keys with it, neural hashes every model file before it reads it,
//! http checks a download against its digest, seclog chains its ledger, and string answers StzSha256 and its HMAC.
//! Until 2026-12-17 each of the five held its own portable copy.
//!
//! The Zig engine's standard library computes SHA-256 with the processor's SHA instructions. Here they run when the
//! processor reports them at run time, so a library still loads at the x86-64-v2 baseline of SUBSTRATE-CPU-01, and
//! the portable compression answers elsewhere; the tests compare the two. PBKDF2 hashes each HMAC key once into two
//! states, so a round is two compressions (Mbed TLS restarts HMAC from the key: four).

/// The first 32 bits of the fractional parts of the cube roots of the first 64 primes.
const K: [u32; 64] = [
    0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5,
    0xd807_aa98, 0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174,
    0xe49b_69c1, 0xefbe_4786, 0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da,
    0x983e_5152, 0xa831_c66d, 0xb003_27c8, 0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967,
    0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13, 0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85,
    0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819, 0xd699_0624, 0xf40e_3585, 0x106a_a070,
    0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a, 0x5b9c_ca4f, 0x682e_6ff3,
    0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7, 0xc671_78f2,
];

const IV: [u32; 8] = [0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19];

type Compress = fn(&mut [u32; 8], &[u8; 64]);

/// One block into the state, in portable Rust.
fn compress_soft(s: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for (i, c) in block.chunks_exact(4).enumerate() {
        w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *s;
    for i in 0..64 {
        let big1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = h.wrapping_add(big1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
        let big0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = big0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (x, y) in s.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *x = x.wrapping_add(y);
    }
}

/// One block into the state with the SHA extensions (Intel's published sequence: the state as ABEF and CDGH, four
/// rounds per message group, the next group from sha256msg1 and sha256msg2).
///
/// # Safety
/// The processor must have the SHA, SSE2, SSSE3 and SSE4.1 instructions.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "sha,sse2,ssse3,sse4.1")]
unsafe fn compress_shani(s: &mut [u32; 8], block: &[u8; 64]) {
    use std::arch::x86_64::{
        __m128i, _mm_add_epi32, _mm_alignr_epi8, _mm_blend_epi16, _mm_loadu_si128, _mm_set_epi64x,
        _mm_sha256msg1_epu32, _mm_sha256msg2_epu32, _mm_sha256rnds2_epu32, _mm_shuffle_epi8, _mm_shuffle_epi32,
        _mm_storeu_si128,
    };
    // SAFETY (every unaligned load and store below): `s` is 8 u32 (two 16-byte halves), `block` 64 bytes (four),
    // `K` 64 u32 (sixteen); every offset stays inside its array.
    unsafe {
        let swap = _mm_set_epi64x(0x0c0d_0e0f_0809_0a0b, 0x0405_0607_0001_0203);
        let sp = s.as_mut_ptr().cast::<__m128i>();
        let dcba = _mm_shuffle_epi32::<0xB1>(_mm_loadu_si128(sp));
        let efgh = _mm_shuffle_epi32::<0x1B>(_mm_loadu_si128(sp.add(1)));
        let mut abef = _mm_alignr_epi8::<8>(dcba, efgh);
        let mut cdgh = _mm_blend_epi16::<0xF0>(efgh, dcba);
        let (abef0, cdgh0) = (abef, cdgh);
        let bp = block.as_ptr().cast::<__m128i>();
        let mut m = [
            _mm_shuffle_epi8(_mm_loadu_si128(bp), swap),
            _mm_shuffle_epi8(_mm_loadu_si128(bp.add(1)), swap),
            _mm_shuffle_epi8(_mm_loadu_si128(bp.add(2)), swap),
            _mm_shuffle_epi8(_mm_loadu_si128(bp.add(3)), swap),
        ];
        let kp = K.as_ptr().cast::<__m128i>();
        for i in 0..16 {
            let wk = _mm_add_epi32(m[i % 4], _mm_loadu_si128(kp.add(i)));
            cdgh = _mm_sha256rnds2_epu32(cdgh, abef, wk);
            abef = _mm_sha256rnds2_epu32(abef, cdgh, _mm_shuffle_epi32::<0x0E>(wk));
            if i < 12 {
                // the group four ahead: W[t-16] + s0(W[t-15]), + W[t-7], + s1(W[t-2])
                let t = _mm_sha256msg1_epu32(m[i % 4], m[(i + 1) % 4]);
                let t = _mm_add_epi32(t, _mm_alignr_epi8::<4>(m[(i + 3) % 4], m[(i + 2) % 4]));
                m[i % 4] = _mm_sha256msg2_epu32(t, m[(i + 3) % 4]);
            }
        }
        abef = _mm_add_epi32(abef, abef0);
        cdgh = _mm_add_epi32(cdgh, cdgh0);
        let feba = _mm_shuffle_epi32::<0x1B>(abef);
        let dchg = _mm_shuffle_epi32::<0xB1>(cdgh);
        _mm_storeu_si128(sp, _mm_blend_epi16::<0xF0>(feba, dchg));
        _mm_storeu_si128(sp.add(1), _mm_alignr_epi8::<8>(dchg, feba));
    }
}

#[cfg(target_arch = "x86_64")]
fn compress_hw(s: &mut [u32; 8], block: &[u8; 64]) {
    // SAFETY: `pick` hands this function out only after the processor answered that it has the four extensions.
    unsafe { compress_shani(s, block) }
}

/// The compression this processor runs best: the SHA instructions when it has them.
fn pick() -> Compress {
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("sha")
            && std::arch::is_x86_feature_detected!("sse2")
            && std::arch::is_x86_feature_detected!("ssse3")
            && std::arch::is_x86_feature_detected!("sse4.1")
        {
            return compress_hw;
        }
    }
    compress_soft
}

fn bytes_of(s: &[u32; 8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (o, w) in out.chunks_exact_mut(4).zip(s) {
        o.copy_from_slice(&w.to_be_bytes());
    }
    out
}

/// A running SHA-256: the state, the bytes of a partial block, and the length so far.
pub struct Sha256 {
    st: [u32; 8],
    buf: [u8; 64],
    n: usize,
    total: u64,
    f: Compress,
}

impl Default for Sha256 {
    fn default() -> Sha256 {
        Sha256::new()
    }
}

impl Sha256 {
    /// A hash of nothing yet.
    pub fn new() -> Sha256 {
        Sha256::from_state(IV, 0, pick())
    }

    fn from_state(st: [u32; 8], total: u64, f: Compress) -> Sha256 {
        Sha256 { st, buf: [0; 64], n: 0, total, f }
    }

    /// More bytes.
    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        while !data.is_empty() {
            let take = (64 - self.n).min(data.len());
            self.buf[self.n..self.n + take].copy_from_slice(&data[..take]);
            self.n += take;
            data = &data[take..];
            if self.n == 64 {
                (self.f)(&mut self.st, &self.buf);
                self.n = 0;
            }
        }
    }

    /// The digest.
    pub fn finish(mut self) -> [u8; 32] {
        let bits = self.total.wrapping_mul(8);
        self.buf[self.n] = 0x80;
        self.buf[self.n + 1..].fill(0);
        if self.n >= 56 {
            (self.f)(&mut self.st, &self.buf);
            self.buf.fill(0);
        }
        self.buf[56..].copy_from_slice(&bits.to_be_bytes());
        (self.f)(&mut self.st, &self.buf);
        bytes_of(&self.st)
    }
}

/// The SHA-256 of `data`.
pub fn digest(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finish()
}

/// HMAC-SHA256 of a 32-byte message from the two keyed states: one block each, the length (64 + 32 bytes) fixed.
fn mac32(ist: &[u32; 8], ost: &[u32; 8], msg: &[u8; 32], f: Compress) -> [u8; 32] {
    let mut b = [0u8; 64];
    b[..32].copy_from_slice(msg);
    b[32] = 0x80;
    b[62] = 0x03; // 96 bytes = 768 bits
    let mut s = *ist;
    f(&mut s, &b);
    b[..32].copy_from_slice(&bytes_of(&s));
    let mut s = *ost;
    f(&mut s, &b);
    bytes_of(&s)
}

/// PBKDF2-HMAC-SHA256 into `out` (1 to 64 bytes, checked by the caller), `rounds` from 1.
pub fn pbkdf2_hmac_sha256(pw: &[u8], salt: &[u8], rounds: u32, out: &mut [u8]) {
    let f = pick();
    let mut key = [0u8; 64];
    if pw.len() > 64 {
        key[..32].copy_from_slice(&digest(pw));
    } else {
        key[..pw.len()].copy_from_slice(pw);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= key[i];
        opad[i] ^= key[i];
    }
    let mut ist = IV;
    f(&mut ist, &ipad);
    let mut ost = IV;
    f(&mut ost, &opad);
    for (bi, chunk) in out.chunks_mut(32).enumerate() {
        let index = u32::try_from(bi + 1).unwrap_or(u32::MAX);
        let mut h = Sha256::from_state(ist, 64, f);
        h.update(salt);
        h.update(&index.to_be_bytes());
        let inner = h.finish();
        let mut h = Sha256::from_state(ost, 64, f);
        h.update(&inner);
        let mut u = h.finish();
        let mut t = u;
        for _ in 1..rounds {
            u = mac32(&ist, &ost, &u, f);
            for (x, y) in t.iter_mut().zip(u) {
                *x ^= y;
            }
        }
        chunk.copy_from_slice(&t[..chunk.len()]);
    }
}

/// The digest as 64 lowercase hex characters.
pub fn hex(digest: &[u8; 32]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push(char::from(D[usize::from(b >> 4)]));
        s.push(char::from(D[usize::from(b & 0x0f)]));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bytes(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    #[test]
    fn fips_examples() {
        assert_eq!(hex(&digest(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(&digest(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(
            hex(&digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(hex(&digest(&vec![b'a'; 1_000_000])), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }

    #[test]
    fn the_two_compressions_agree() {
        let hw = pick();
        for seed in 0..64u8 {
            let mut b = [0u8; 64];
            b.copy_from_slice(&bytes(64, seed));
            let (mut x, mut y) = (IV, IV);
            compress_soft(&mut x, &b);
            hw(&mut y, &b);
            assert_eq!(x, y, "seed {seed}");
        }
    }

    #[test]
    fn pieces_hash_as_the_whole() {
        let d = bytes(1000, 5);
        for cut in [0usize, 1, 55, 56, 63, 64, 65, 127, 128, 500, 999, 1000] {
            let mut h = Sha256::new();
            h.update(&d[..cut]);
            h.update(&d[cut..]);
            assert_eq!(h.finish(), digest(&d), "cut {cut}");
        }
    }

    #[test]
    fn pbkdf2_rfc7914_vector() {
        let mut out = [0u8; 64];
        pbkdf2_hmac_sha256(b"passwd", b"salt", 1, &mut out);
        let want = "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc49ca9cccf179b645991664b39d77ef317c71b845b1e30bd509112041d3a19783";
        assert_eq!(out.iter().map(|b| format!("{b:02x}")).collect::<String>(), want);
    }
}
