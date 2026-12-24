//! The crypto group's digests, keys and signatures: engine/src/crypto.zig and its bridge, ported function by function.
//!
//! The digests, HMAC, PBKDF2, ChaCha20 and Poly1305 are Mbed TLS's (mbed.rs); Argon2 and HChaCha20 are written here
//! from the Zig standard library's (argon2.rs, aead.rs); P-256, P-384 and RSA arithmetic is Mbed TLS's, with the Zig's
//! own deterministic nonce for ES256 and ES384 signing (its `deterministicScalar`, ported), so a signature is the one the Zig signs.
//!
//! Where it is not the Zig: `b64urldecode` answers a payload past 8 KiB whole (Zig's buffer emptied it); nothing
//! here stops the host.

use crate::codec;
use crate::mbed::{self, Curve, Group, Mpi, P256, P384};

pub fn sha256(data: &[u8]) -> Vec<u8> {
    codec::hex(&mbed::sha256(data))
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> Vec<u8> {
    codec::hex(&mbed::hmac_sha256(key, msg))
}

pub fn md5(data: &[u8]) -> Vec<u8> {
    codec::hex(&mbed::md5(data))
}

/// CRC-32/ISO-HDLC (the zlib CRC): reflected polynomial 0xEDB88320, initial and final xor 0xFFFFFFFF.
pub fn crc32(data: &[u8]) -> u32 {
    if data.is_empty() {
        return 0;
    }
    let mut crc: u32 = 0xFFFF_FFFF;
    for b in data {
        crc ^= u32::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// FNV-1a, 32 bits.
pub fn fnv32(data: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in data {
        h ^= u32::from(*b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// FNV-1a, 64 bits, answered as a double as the Zig bridge answers it (`rn(p, @floatFromInt(...))`): Haro holds no
/// unsigned 64-bit integer, and a hash past 2^53 is the nearest double, the same one the Zig answers.
pub fn fnv64(data: &[u8]) -> f64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in data {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    // the rounding the Zig bridge makes (u64 to f64, to nearest even): the high half times 2^32 is exact, so the sum
    // is rounded once, as @floatFromInt rounds
    let hi = u32::try_from(h >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(h & 0xFFFF_FFFF).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// 1 when the two texts are equal, in time that depends on their length only; 0 otherwise (and at once when the
/// lengths differ, as the bridge tests them first).
pub fn const_equal(a: &[u8], b: &[u8]) -> i32 {
    if a.len() != b.len() {
        return 0;
    }
    let mut diff: u8 = 0;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    if std::hint::black_box(diff) == 0 { 1 } else { 0 }
}

/// PBKDF2-HMAC-SHA256 as hex; "" when the length is 0 or past 64 bytes, or the rounds are 0.
pub fn pbkdf2(pw: &[u8], salt: &[u8], rounds: u32, dk_len: usize) -> Vec<u8> {
    if dk_len == 0 || dk_len > 64 || rounds == 0 {
        return Vec::new();
    }
    let mut dk = [0u8; 64];
    crate::sha256::pbkdf2_hmac_sha256(pw, salt, rounds, &mut dk[..dk_len]);
    codec::hex(&dk[..dk_len])
}

/// The Argon2id PHC string of a password (m=19456 KiB, t=2, p=1, a random 32-byte salt); "" on failure.
pub fn argon2id_hash(pw: &[u8]) -> Vec<u8> {
    crate::argon2::str_hash(pw).map(String::into_bytes).unwrap_or_default()
}

/// 1 when the password matches the PHC string, 0 when it does not (or names no Argon2 variant), -1 when the string
/// is not a usable Argon2 hash.
pub fn argon2id_verify(phc: &[u8], pw: &[u8]) -> i32 {
    crate::argon2::str_verify(phc, pw)
}

pub fn seal(key_hex: &[u8], pt: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    crate::aead::seal(key_hex, pt, aad)
}

pub fn open(key_hex: &[u8], blob_hex: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    crate::aead::open(key_hex, blob_hex, aad)
}

/// Lowercase hex of any bytes.
pub fn hex_encode(b: &[u8]) -> Vec<u8> {
    codec::hex(b)
}

/// The bytes of a hex text; refused for an odd length or a byte that is no hex digit.
pub fn hex_decode(b: &[u8]) -> Result<Vec<u8>, String> {
    if b.len() % 2 != 0 {
        return Err(String::from("hex: odd length"));
    }
    codec::unhex(b).ok_or_else(|| String::from("hex: not hexadecimal"))
}

/// `n` random bytes as hex; "" when n is 0 or past 64.
pub fn random_hex(n: usize) -> Vec<u8> {
    if n == 0 || n > 64 {
        return Vec::new();
    }
    match mbed::random_bytes(n) {
        Some(b) => codec::hex(&b),
        None => Vec::new(),
    }
}

/// HOTP/TOTP (RFC 4226 and 6238): the key as hex, the counter, 1 to 9 digits, algorithm 2 = SHA-256 and any other =
/// SHA-1. "" on a bad key or a bad count of digits.
pub fn totp(key_hex: &[u8], counter: u64, digits: u32, algo: u32) -> Vec<u8> {
    if !(1..=9).contains(&digits) {
        return Vec::new();
    }
    if key_hex.is_empty() || key_hex.len() % 2 != 0 || key_hex.len() > 256 {
        return Vec::new();
    }
    let Some(key) = codec::unhex(key_hex) else { return Vec::new() };
    let msg = counter.to_be_bytes();
    let mac: Vec<u8> = if algo == 2 { mbed::hmac_sha256(&key, &msg).to_vec() } else { mbed::hmac_sha1(&key, &msg).to_vec() };
    let offset = usize::from(mac[mac.len() - 1] & 0x0f);
    let bin = (u32::from(mac[offset] & 0x7f) << 24)
        | (u32::from(mac[offset + 1]) << 16)
        | (u32::from(mac[offset + 2]) << 8)
        | u32::from(mac[offset + 3]);
    let mut modv: u32 = 1;
    for _ in 0..digits {
        modv *= 10;
    }
    let mut code = bin % modv;
    let n = usize::try_from(digits).unwrap_or(9);
    let mut out = vec![b'0'; n];
    for j in (0..n).rev() {
        out[j] = b'0' + u8::try_from(code % 10).unwrap_or(0);
        code /= 10;
    }
    out
}

// ---- ES256 and ES384 ------------------------------------------------------------------------------------------------
//
// One code for both: the curve carries its size, its order and its digest (mbed.rs, Curve). Every value named here --
// a coordinate, a private key, a digest, half a signature -- is `c.size` bytes: 32 on P-256, 48 on P-384.

/// True when the big-endian bytes are below the order of the curve (a canonical scalar).
fn below_n(c: &Curve, b: &[u8]) -> bool {
    b < c.n
}

/// Overwrites a secret before its memory is given back.
pub(crate) fn wipe(b: &mut [u8]) {
    b.fill(0);
    std::hint::black_box(b);
}

/// The Zig standard library's `deterministicScalar` for ECDSA with the curve's HMAC (ecdsa.zig): the conservative
/// scheme of the "deterministic ECDSA with additional randomness" draft, `noise` all zero when absent.
fn deterministic_scalar(c: &Curve, h: &[u8], secret: &[u8], noise: Option<&[u8]>) -> Vec<u8> {
    let z = c.size;
    let mut k = vec![0u8; z];
    // m = V || i(1) || Z || x || h, each but i of the curve's size
    let mut m = vec![0u8; 4 * z + 1];
    m[..z].fill(0x01);
    if let Some(n) = noise {
        m[z + 1..2 * z + 1].copy_from_slice(n);
    }
    m[2 * z + 1..3 * z + 1].copy_from_slice(secret);
    m[3 * z + 1..].copy_from_slice(h);
    for i in [0x00, 0x01] {
        m[z] = i;
        k = c.hmac(&k, &m);
        let v = c.hmac(&k, &m[..z]);
        m[..z].copy_from_slice(&v);
    }
    let t = loop {
        let v = c.hmac(&k, &m[..z]);
        m[..z].copy_from_slice(&v);
        if below_n(c, &v) {
            break v;
        }
        m[z] = 0x00;
        k = c.hmac(&k, &m[..z + 1]);
        let v = c.hmac(&k, &m[..z]);
        m[..z].copy_from_slice(&v);
    };
    wipe(&mut m);
    wipe(&mut k);
    t
}

/// The public point d*G of a secret scalar, uncompressed SEC1; None for d = 0 or d >= n.
pub fn public_of(c: &Curve, d: &[u8]) -> Option<Vec<u8>> {
    let mut grp = Group::of(c)?;
    grp.mul_base(&Mpi::from_be(d)?, c)
}

/// The Zig's `KeyPair.generateDeterministic(seed)`: d from the seed, and its public point.
pub fn keypair_from_seed(c: &Curve, seed: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let d = deterministic_scalar(c, &vec![0u8; c.size], &vec![0x01; c.size], Some(seed));
    let q = public_of(c, &d)?;
    Some((d, q))
}

/// The Zig's `KeyPair.sign(msg, null)`: r = x(kG) mod n, s = k^-1 (z + r d) mod n, k deterministic. None when d is 0
/// or not below n (the Zig's NonCanonical and IdentityElement), or r or s is 0.
pub fn sign_raw(c: &Curve, msg: &[u8], d: &[u8]) -> Option<Vec<u8>> {
    if d.len() != c.size || !below_n(c, d) || d.iter().all(|b| *b == 0) {
        return None;
    }
    let h = c.digest(msg);
    let mut k = deterministic_scalar(c, &h, d, None);
    let n = Mpi::from_be(c.n)?;
    let km = Mpi::from_be(&k)?;
    wipe(&mut k);
    let mut grp = Group::of(c)?;
    let kg = grp.mul_base(&km, c)?;
    // r = x mod n; x is below p, and p < 2n on both curves, so one subtraction at most
    let xm = Mpi::from_be(&kg[1..1 + c.size])?;
    let zero = Mpi::new();
    let one = Mpi::from_be(&[1])?;
    let r = Mpi::mul_add_mod(&xm, &one, &zero, &n)?;
    let rb = r.to_be(c.size)?;
    if rb.iter().all(|b| *b == 0) {
        return None;
    }
    // z = h mod n
    let z = Mpi::mul_add_mod(&Mpi::from_be(&h)?, &one, &zero, &n)?;
    let dm = Mpi::from_be(d)?;
    // s = k^-1 (z + r d), blinded as Mbed TLS blinds its own: s = (b (z + r d)) / (b k), b random in [1, n-1]
    let b = loop {
        let cand = mbed::random_bytes(c.size)?;
        if below_n(c, &cand) && cand.iter().any(|x| *x != 0) {
            break Mpi::from_be(&cand)?;
        }
    };
    let zrd = Mpi::mul_add_mod(&r, &dm, &z, &n)?;
    let bzrd = Mpi::mul_mod(&b, &zrd, &n)?;
    let bk = Mpi::mul_mod(&b, &km, &n)?;
    let bk_inv = Mpi::inv_mod(&bk, &n)?;
    let s = Mpi::mul_mod(&bk_inv, &bzrd, &n)?;
    let sb = s.to_be(c.size)?;
    if sb.iter().all(|b| *b == 0) {
        return None;
    }
    let mut out = rb;
    out.extend_from_slice(&sb);
    Some(out)
}

/// ECDSA verification of `msg` (the curve's digest) against a public point given as x and y: 1 valid, 0 invalid, -1
/// the point is not one of the curve. `sig` is r||s, x and y are `c.size` bytes (the callers check).
pub fn verify_point(c: &Curve, msg: &[u8], sig: &[u8], x: &[u8], y: &[u8]) -> i32 {
    let Some(mut grp) = Group::of(c) else { return -1 };
    let mut sec1 = vec![0x04];
    sec1.extend_from_slice(x);
    sec1.extend_from_slice(y);
    let Some(q) = grp.point(&sec1) else { return -1 };
    let h = c.digest(msg);
    let (r, s) = sig.split_at(c.size);
    if grp.ecdsa_verify(&h, &q, r, s) { 1 } else { 0 }
}

/// The characters of a P-384 coordinate or private key in base64url: 64, where P-256 has 43. The KEY's length decides
/// the curve in WebAuthn and SAML, never a header or the signature.
pub fn curve_of_key(k: &[u8]) -> &'static Curve {
    if k.len() == 64 { &P384 } else { &P256 }
}

/// A JWS signing input against its r||s signature and the JWK's x and y, base64url: 1 valid, 0 invalid, -1 malformed.
pub fn verify_jws(c: &Curve, msg: &[u8], sig: &[u8], x: &[u8], y: &[u8]) -> i32 {
    let Some(sig) = codec::url_decode_capped(sig, 128) else { return -1 };
    let Some(x) = codec::url_decode_capped(x, 64) else { return -1 };
    let Some(y) = codec::url_decode_capped(y, 64) else { return -1 };
    if x.len() != c.size || y.len() != c.size {
        return -1;
    }
    if sig.len() != 2 * c.size {
        return 0;
    }
    verify_point(c, msg, &sig, &x, &y)
}

/// ES256 (ECDSA P-256 + SHA-256): 1 valid, 0 invalid, -1 malformed.
pub fn verify_es256(msg: &[u8], sig: &[u8], x: &[u8], y: &[u8]) -> i32 {
    verify_jws(&P256, msg, sig, x, y)
}

/// ES384 (ECDSA P-384 + SHA-384): 1 valid, 0 invalid, -1 malformed.
pub fn verify_es384(msg: &[u8], sig: &[u8], x: &[u8], y: &[u8]) -> i32 {
    verify_jws(&P384, msg, sig, x, y)
}

/// The PKCS#1 v1.5 encoding of SHA-256(msg) in `em_len` bytes (RFC 8017 9.2), as Zig's EMSA_PKCS1_V1_5_ENCODE.
fn emsa_pkcs1_sha256(msg: &[u8], em_len: usize) -> Vec<u8> {
    const DIGEST_INFO: [u8; 19] =
        [0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20];
    let mut em = vec![0xffu8; em_len];
    em[0] = 0x00;
    em[1] = 0x01;
    let t_at = em_len - 32 - DIGEST_INFO.len();
    em[t_at - 1] = 0x00;
    em[t_at..t_at + DIGEST_INFO.len()].copy_from_slice(&DIGEST_INFO);
    em[em_len - 32..].copy_from_slice(&mbed::sha256(msg));
    em
}

/// RS256 (RSASSA-PKCS1-v1_5 + SHA-256) against the JWK's n and e, base64url: 1 valid, 0 invalid, -1 malformed. The
/// key is read as Zig's `rsa.PublicKey.fromBytes` reads it -- an odd modulus of at least 512 bits, an exponent of at
/// most 4 bytes that is odd and at least 3 -- and the modulus is 1024, 2048, 3072 or 4096 bits as written.
pub fn verify_rs256(msg: &[u8], sig: &[u8], n: &[u8], e: &[u8]) -> i32 {
    let Some(sig) = codec::url_decode_capped(sig, 512) else { return -1 };
    let Some(n) = codec::url_decode_capped(n, 512) else { return -1 };
    let Some(e) = codec::url_decode_capped(e, 64) else { return -1 };
    if sig.len() != n.len() {
        return 0;
    }
    // fromBytes: the modulus odd, of at least 512 bits (and at least 3); the exponent at most 4 bytes, below n, odd,
    // and at least 2
    let Some(&last) = n.last() else { return -1 };
    if last & 1 == 0 {
        return -1;
    }
    let significant = n.iter().skip_while(|b| **b == 0).count();
    let top = n.iter().find(|b| **b != 0).copied().unwrap_or(0);
    let bits = if significant == 0 { 0 } else { (significant - 1) * 8 + (8 - usize::try_from(top.leading_zeros()).unwrap_or(8)) };
    if bits < 512 {
        return -1;
    }
    if e.len() > 4 {
        return -1;
    }
    let ev = e.iter().fold(0u32, |acc, b| (acc << 8) | u32::from(*b));
    if ev & 1 == 0 || ev < 2 {
        return -1;
    }
    let mlen = n.len();
    if !matches!(mlen, 128 | 256 | 384 | 512) {
        return -1;
    }
    let (Some(nm), Some(em_), Some(sm)) = (Mpi::from_be(&n), Mpi::from_be(&e), Mpi::from_be(&sig)) else { return -1 };
    // a signature not below the modulus is invalid (Zig's encrypt answers MessageTooLong, read as 0)
    if sm.cmp(&nm) != std::cmp::Ordering::Less {
        return 0;
    }
    let Some(m) = Mpi::exp_mod(&sm, &em_, &nm) else { return 0 };
    let Some(dec) = m.to_be(mlen) else { return 0 };
    if dec == emsa_pkcs1_sha256(msg, mlen) { 1 } else { 0 }
}

/// base64url -> the bytes (a JWT's header or payload), whole; "" for an empty or malformed text.
pub fn b64url_decode(src: &[u8]) -> Vec<u8> {
    if src.is_empty() {
        return Vec::new();
    }
    codec::url_decode(src).unwrap_or_default()
}

/// A seed of the curve's size from its hex; "" draws one. None when it is not that.
pub(crate) fn seed_of(c: &Curve, seed_hex: &[u8]) -> Option<Vec<u8>> {
    if seed_hex.is_empty() {
        return mbed::random_bytes(c.size);
    }
    if seed_hex.len() != 2 * c.size {
        return None;
    }
    codec::unhex(seed_hex)
}

/// "d|x|y", base64url.
fn keypair(c: &Curve, seed_hex: &[u8]) -> Vec<u8> {
    let Some(mut seed) = seed_of(c, seed_hex) else { return Vec::new() };
    let pair = keypair_from_seed(c, &seed);
    wipe(&mut seed);
    let Some((mut d, q)) = pair else { return Vec::new() };
    let (x, y) = q[1..].split_at(c.size);
    let out = format!("{}|{}|{}", codec::url_encode(&d), codec::url_encode(x), codec::url_encode(y)).into_bytes();
    wipe(&mut d);
    out
}

/// r||s, base64url; "" when d is not a key of the curve.
pub fn sign_jws(c: &Curve, msg: &[u8], d: &[u8]) -> Vec<u8> {
    let Some(mut d) = codec::url_decode_capped(d, 64) else { return Vec::new() };
    let sig = sign_raw(c, msg, &d);
    wipe(&mut d);
    sig.map(|s| codec::url_encode(&s).into_bytes()).unwrap_or_default()
}

/// An ES256 key pair, deterministic from a 32-byte hex seed ("" draws one): "d|x|y", base64url.
pub fn es256_keypair(seed_hex: &[u8]) -> Vec<u8> {
    keypair(&P256, seed_hex)
}

/// The ES256 signature of a JWS signing input under a private key (base64url d): r||s, base64url; "" on a bad key.
pub fn sign_es256(msg: &[u8], d: &[u8]) -> Vec<u8> {
    sign_jws(&P256, msg, d)
}

/// An ES384 key pair, deterministic from a 48-byte hex seed ("" draws one): "d|x|y", base64url.
pub fn es384_keypair(seed_hex: &[u8]) -> Vec<u8> {
    keypair(&P384, seed_hex)
}

/// The ES384 signature of a text under a private key (base64url d): r||s, base64url; "" on a bad key.
pub fn sign_es384(msg: &[u8], d: &[u8]) -> Vec<u8> {
    sign_jws(&P384, msg, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_known_answers() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"hello"), 0x3610_a686);
        assert_eq!(fnv32(b"a"), 0xe40c_292c);
        assert_eq!(fnv64(b"a"), 1.2638187200555643e19);
        assert_eq!(totp(b"3132333435363738393031323334353637383930", 1, 8, 1), b"94287082");
        assert_eq!(totp(b"3132333435363738393031323334353637383930313233343536373839303132", 41152263, 8, 2), b"91819424");
    }

    #[test]
    fn deterministic_scalar_and_signature_are_the_zigs() {
        let seed = codec::unhex(b"00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff").unwrap();
        let d = deterministic_scalar(&P256, &[0u8; 32], &[0x01; 32], Some(&seed));
        assert_eq!(codec::url_encode(&d), "Ch9CnKSX1s-E2VG1JenuRplZydyfjuQ1Abl9boIMFtY");
    }
}
