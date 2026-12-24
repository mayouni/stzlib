//! Safe Rust over the Mbed TLS calls of ffi.rs. Every `unsafe` of the group that reaches C is in this file or in
//! secret.rs (the page locks), one call each, with its SAFETY comment.
//!
//! The hashes, HMAC, PBKDF2, ChaCha20 and Poly1305 are Mbed TLS's one-shot functions, which need no context. The
//! random bytes come from one CTR_DRBG seeded from Mbed TLS's entropy sources (on Windows the system's generator), kept
//! in a static Mutex as x509.zig keeps its `g_drbg` in a file-level var; Zig's std.crypto.random answered the other
//! random draws of the group, and the same generator answers them here.

use crate::ffi::{self, DrbgBuf, EntropyBuf, GroupBuf, MpiBuf, Opaque, PointBuf};
use std::ffi::{c_int, c_void};
use std::sync::{Mutex, MutexGuard};

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    // SAFETY: data is len bytes; out has the 32 bytes SHA-256 writes; is224 = 0.
    let r = unsafe { ffi::mbedtls_sha256(data.as_ptr(), data.len(), out.as_mut_ptr(), 0) };
    assert_eq!(r, 0, "mbedtls_sha256 failed");
    out
}

pub fn sha384(data: &[u8]) -> [u8; 48] {
    let mut out = [0u8; 48];
    // SAFETY: data is len bytes; out has the 48 bytes SHA-384 writes (is384 = 1).
    let r = unsafe { ffi::mbedtls_sha512(data.as_ptr(), data.len(), out.as_mut_ptr(), 1) };
    assert_eq!(r, 0, "mbedtls_sha512 failed");
    out
}

pub fn md5(data: &[u8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    // SAFETY: data is len bytes; out has the 16 bytes MD5 writes.
    let r = unsafe { ffi::mbedtls_md5(data.as_ptr(), data.len(), out.as_mut_ptr()) };
    assert_eq!(r, 0, "mbedtls_md5 failed");
    out
}

/// HMAC with SHA-256 (md type 9), SHA-384 (10) or SHA-1 (5); `out` is the digest's size.
fn hmac(md: c_int, key: &[u8], msg: &[u8], out: &mut [u8]) {
    // SAFETY: a lookup in Mbed TLS's static table of digests; it answers a pointer into that table or null.
    let info = unsafe { ffi::mbedtls_md_info_from_type(md) };
    assert!(!info.is_null(), "no digest {md} in this Mbed TLS");
    // SAFETY: info is a digest of the table; key and msg are their lengths; out has room for the digest (the callers
    // pass 32 bytes for SHA-256, 48 for SHA-384 and 20 for SHA-1).
    let r = unsafe { ffi::mbedtls_md_hmac(info, key.as_ptr(), key.len(), msg.as_ptr(), msg.len(), out.as_mut_ptr()) };
    assert_eq!(r, 0, "mbedtls_md_hmac failed");
}

pub fn hmac_sha256(key: &[u8], msg: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    hmac(ffi::MD_SHA256, key, msg, &mut out);
    out
}

pub fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut out = [0u8; 20];
    hmac(5, key, msg, &mut out);
    out
}

/// PBKDF2-HMAC-SHA256 into `out` (1 to 64 bytes, checked by the caller), `rounds` from 1. The group derives its
/// keys with sha256.rs; this one is kept as the reference its tests compare against.
#[cfg(test)]
pub fn pbkdf2_sha256(pw: &[u8], salt: &[u8], rounds: u32, out: &mut [u8]) {
    let len = u32::try_from(out.len()).expect("a derived key of at most 64 bytes");
    // SAFETY: pw, salt and out are their lengths; out receives exactly key_length bytes.
    let r = unsafe {
        ffi::mbedtls_pkcs5_pbkdf2_hmac_ext(
            ffi::MD_SHA256,
            pw.as_ptr(),
            pw.len(),
            salt.as_ptr(),
            salt.len(),
            rounds,
            len,
            out.as_mut_ptr(),
        )
    };
    assert_eq!(r, 0, "mbedtls_pkcs5_pbkdf2_hmac_ext failed");
}

/// ChaCha20 (RFC 8439: 96-bit nonce, 32-bit block counter) over `data`.
pub fn chacha20(key: &[u8; 32], nonce: &[u8; 12], counter: u32, data: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; data.len()];
    if data.is_empty() {
        return out;
    }
    // SAFETY: key 32 bytes, nonce 12 bytes, data and out both data.len() bytes.
    let r = unsafe {
        ffi::mbedtls_chacha20_crypt(key.as_ptr(), nonce.as_ptr(), counter, data.len(), data.as_ptr(), out.as_mut_ptr())
    };
    assert_eq!(r, 0, "mbedtls_chacha20_crypt failed");
    out
}

/// Poly1305 (RFC 8439) of `msg` under the one-time key.
pub fn poly1305(key: &[u8; 32], msg: &[u8]) -> [u8; 16] {
    let mut mac = [0u8; 16];
    // SAFETY: key 32 bytes, msg its length, mac the 16 bytes written.
    let r = unsafe { ffi::mbedtls_poly1305_mac(key.as_ptr(), msg.as_ptr(), msg.len(), mac.as_mut_ptr()) };
    assert_eq!(r, 0, "mbedtls_poly1305_mac failed");
    mac
}

// ---- random bytes ---------------------------------------------------------------------------------------------------

/// The entropy pool and the CTR_DRBG over it. Boxed, so their addresses never move: the generator keeps a pointer to
/// the pool.
pub struct Rng {
    _entropy: Box<EntropyBuf>,
    drbg: Box<DrbgBuf>,
}

// SAFETY: an Rng is only ever reached through the Mutex below, one thread at a time; Mbed TLS keeps no thread-local
// state for these contexts.
unsafe impl Send for Rng {}

static RNG: Mutex<Option<Rng>> = Mutex::new(None);

/// The process's generator, seeded on first use ("softanza-rsa", as x509.zig seeds its own); None when the entropy
/// sources gave nothing.
pub fn rng() -> Option<MutexGuard<'static, Option<Rng>>> {
    let mut g = RNG.lock().unwrap_or_else(|p| p.into_inner());
    if g.is_none() {
        let mut entropy = Opaque::boxed();
        let mut drbg = Opaque::boxed();
        let pers = b"softanza-rsa";
        // SAFETY: both contexts are zeroed buffers larger than their C structures, initialised here before any use;
        // the seed call keeps the pool's address, which the Box keeps fixed.
        let r = unsafe {
            ffi::mbedtls_entropy_init(entropy.ptr());
            ffi::mbedtls_ctr_drbg_init(drbg.ptr());
            ffi::mbedtls_ctr_drbg_seed(drbg.ptr(), ffi::mbedtls_entropy_func, entropy.ptr(), pers.as_ptr(), pers.len())
        };
        if r != 0 {
            return None;
        }
        *g = Some(Rng { _entropy: entropy, drbg });
    }
    Some(g)
}

impl Rng {
    /// The generator's pointer, for a call of Mbed TLS that takes `f_rng` and `p_rng`.
    pub fn p_rng(&mut self) -> *mut c_void {
        self.drbg.ptr()
    }

    pub fn f_rng() -> ffi::FRng {
        ffi::mbedtls_ctr_drbg_random
    }

    /// Fills `out`; false when the generator failed.
    pub fn fill(&mut self, out: &mut [u8]) -> bool {
        for chunk in out.chunks_mut(ffi::CTR_DRBG_MAX_REQUEST) {
            // SAFETY: p_rng is the seeded generator; chunk is at most the generator's largest request.
            let r = unsafe { ffi::mbedtls_ctr_drbg_random(self.drbg.ptr(), chunk.as_mut_ptr(), chunk.len()) };
            if r != 0 {
                return false;
            }
        }
        true
    }
}

/// `n` random bytes from the process's generator; None when it cannot answer.
pub fn random_bytes(n: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; n];
    let mut g = rng()?;
    let ok = g.as_mut()?.fill(&mut out);
    if ok { Some(out) } else { None }
}

// ---- big numbers --------------------------------------------------------------------------------------------------

/// An `mbedtls_mpi`, initialised at birth and freed at drop.
pub struct Mpi(Box<MpiBuf>);

impl Mpi {
    pub fn new() -> Mpi {
        let mut b = MpiBuf::boxed();
        // SAFETY: b is a zeroed buffer larger than mbedtls_mpi; init sets it to zero.
        unsafe { ffi::mbedtls_mpi_init(b.ptr()) };
        Mpi(b)
    }

    pub fn from_be(bytes: &[u8]) -> Option<Mpi> {
        let mut m = Mpi::new();
        // SAFETY: m is an initialised mpi; bytes is its length.
        let r = unsafe { ffi::mbedtls_mpi_read_binary(m.ptr(), bytes.as_ptr(), bytes.len()) };
        if r == 0 { Some(m) } else { None }
    }

    pub fn ptr(&mut self) -> *mut c_void {
        self.0.ptr()
    }

    pub fn cptr(&self) -> *const c_void {
        self.0.0.as_ptr().cast()
    }

    /// Its size in bytes, without leading zeros.
    pub fn size(&self) -> usize {
        // SAFETY: self is an initialised mpi.
        unsafe { ffi::mbedtls_mpi_size(self.cptr()) }
    }

    /// Big-endian, `len` bytes (leading zeros added); None when it does not fit.
    pub fn to_be(&self, len: usize) -> Option<Vec<u8>> {
        let mut out = vec![0u8; len];
        // SAFETY: self is an initialised mpi; out is len bytes.
        let r = unsafe { ffi::mbedtls_mpi_write_binary(self.cptr(), out.as_mut_ptr(), out.len()) };
        if r == 0 { Some(out) } else { None }
    }

    /// Big-endian, without leading zeros.
    pub fn to_be_min(&self) -> Option<Vec<u8>> {
        self.to_be(self.size())
    }

    pub fn cmp(&self, other: &Mpi) -> std::cmp::Ordering {
        // SAFETY: both are initialised mpi.
        let c = unsafe { ffi::mbedtls_mpi_cmp_mpi(self.cptr(), other.cptr()) };
        c.cmp(&0)
    }

    /// (a * b + c) mod n
    pub fn mul_add_mod(a: &Mpi, b: &Mpi, c: &Mpi, n: &Mpi) -> Option<Mpi> {
        let mut t = Mpi::new();
        let mut u = Mpi::new();
        let mut v = Mpi::new();
        // SAFETY: every operand is an initialised mpi; t, u and v are distinct outputs.
        let r = unsafe {
            let mut r = ffi::mbedtls_mpi_mul_mpi(t.ptr(), a.cptr(), b.cptr());
            if r == 0 {
                r = ffi::mbedtls_mpi_add_mpi(u.ptr(), t.cptr(), c.cptr());
            }
            if r == 0 {
                r = ffi::mbedtls_mpi_mod_mpi(v.ptr(), u.cptr(), n.cptr());
            }
            r
        };
        if r == 0 { Some(v) } else { None }
    }

    /// (a * b) mod n
    pub fn mul_mod(a: &Mpi, b: &Mpi, n: &Mpi) -> Option<Mpi> {
        let mut t = Mpi::new();
        let mut v = Mpi::new();
        // SAFETY: every operand is an initialised mpi; t and v are distinct outputs.
        let r = unsafe {
            let mut r = ffi::mbedtls_mpi_mul_mpi(t.ptr(), a.cptr(), b.cptr());
            if r == 0 {
                r = ffi::mbedtls_mpi_mod_mpi(v.ptr(), t.cptr(), n.cptr());
            }
            r
        };
        if r == 0 { Some(v) } else { None }
    }

    /// a^-1 mod n
    pub fn inv_mod(a: &Mpi, n: &Mpi) -> Option<Mpi> {
        let mut x = Mpi::new();
        // SAFETY: a and n are initialised mpi, x a distinct output.
        let r = unsafe { ffi::mbedtls_mpi_inv_mod(x.ptr(), a.cptr(), n.cptr()) };
        if r == 0 { Some(x) } else { None }
    }

    /// a^e mod n (n odd)
    pub fn exp_mod(a: &Mpi, e: &Mpi, n: &Mpi) -> Option<Mpi> {
        let mut x = Mpi::new();
        // SAFETY: a, e and n are initialised mpi, x a distinct output; no precomputed R^2 is passed.
        let r = unsafe { ffi::mbedtls_mpi_exp_mod(x.ptr(), a.cptr(), e.cptr(), n.cptr(), std::ptr::null_mut()) };
        if r == 0 { Some(x) } else { None }
    }
}

impl Default for Mpi {
    fn default() -> Self {
        Mpi::new()
    }
}

impl Drop for Mpi {
    fn drop(&mut self) {
        // SAFETY: self was initialised by mbedtls_mpi_init and is freed once.
        unsafe { ffi::mbedtls_mpi_free(self.ptr()) };
    }
}

// ---- P-256 and P-384 ----------------------------------------------------------------------------------------------------------

/// The order n of P-256's base point, big-endian (SEC 2, FIPS 186-4 D.1.2.3).
const P256_N: [u8; 32] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xBC, 0xE6, 0xFA, 0xAD,
    0xA7, 0x17, 0x9E, 0x84, 0xF3, 0xB9, 0xCA, 0xC2, 0xFC, 0x63, 0x25, 0x51,
];

/// The base point G of P-256, uncompressed SEC1 (SEC 2, FIPS 186-4 D.1.2.3).
const P256_G: [u8; 65] = [
    0x04, 0x6B, 0x17, 0xD1, 0xF2, 0xE1, 0x2C, 0x42, 0x47, 0xF8, 0xBC, 0xE6, 0xE5, 0x63, 0xA4, 0x40, 0xF2, 0x77, 0x03, 0x7D,
    0x81, 0x2D, 0xEB, 0x33, 0xA0, 0xF4, 0xA1, 0x39, 0x45, 0xD8, 0x98, 0xC2, 0x96, 0x4F, 0xE3, 0x42, 0xE2, 0xFE, 0x1A, 0x7F,
    0x9B, 0x8E, 0xE7, 0xEB, 0x4A, 0x7C, 0x0F, 0x9E, 0x16, 0x2B, 0xCE, 0x33, 0x57, 0x6B, 0x31, 0x5E, 0xCE, 0xCB, 0xB6, 0x40,
    0x68, 0x37, 0xBF, 0x51, 0xF5,
];

/// The order n of P-384's base point, big-endian (SEC 2, FIPS 186-4 D.1.2.4).
const P384_N: [u8; 48] = [
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0xC7, 0x63, 0x4D, 0x81, 0xF4, 0x37, 0x2D, 0xDF, 0x58, 0x1A, 0x0D, 0xB2, 0x48, 0xB0, 0xA7, 0x7A,
    0xEC, 0xEC, 0x19, 0x6A, 0xCC, 0xC5, 0x29, 0x73,
];

/// The base point G of P-384, uncompressed SEC1 (SEC 2, FIPS 186-4 D.1.2.4).
const P384_G: [u8; 97] = [
    0x04, 0xAA, 0x87, 0xCA, 0x22, 0xBE, 0x8B, 0x05, 0x37, 0x8E, 0xB1, 0xC7, 0x1E, 0xF3, 0x20, 0xAD, 0x74, 0x6E, 0x1D, 0x3B,
    0x62, 0x8B, 0xA7, 0x9B, 0x98, 0x59, 0xF7, 0x41, 0xE0, 0x82, 0x54, 0x2A, 0x38, 0x55, 0x02, 0xF2, 0x5D, 0xBF, 0x55, 0x29,
    0x6C, 0x3A, 0x54, 0x5E, 0x38, 0x72, 0x76, 0x0A, 0xB7, 0x36, 0x17, 0xDE, 0x4A, 0x96, 0x26, 0x2C, 0x6F, 0x5D, 0x9E, 0x98,
    0xBF, 0x92, 0x92, 0xDC, 0x29, 0xF8, 0xF4, 0x1D, 0xBD, 0x28, 0x9A, 0x14, 0x7C, 0xE9, 0xDA, 0x31, 0x13, 0xB5, 0xF0, 0xB8,
    0xC0, 0x0A, 0x60, 0xB1, 0xCE, 0x1D, 0x7E, 0x81, 0x9D, 0x7A, 0x43, 0x1D, 0x7C, 0x90, 0xEA, 0x0E, 0x5F,
];

/// A curve and the digest signed with it: ES256 is P-256 with SHA-256, ES384 is P-384 with SHA-384.
pub struct Curve {
    id: c_int,
    md: c_int,
    /// The bytes of a coordinate, a private key, the digest, and half a signature.
    pub size: usize,
    /// The order of the base point, big-endian, `size` bytes.
    pub n: &'static [u8],
    g: &'static [u8],
}

pub static P256: Curve = Curve { id: ffi::ECP_DP_SECP256R1, md: ffi::MD_SHA256, size: 32, n: &P256_N, g: &P256_G };
pub static P384: Curve = Curve { id: ffi::ECP_DP_SECP384R1, md: ffi::MD_SHA384, size: 48, n: &P384_N, g: &P384_G };

impl Curve {
    /// The digest of `msg` that is signed on this curve.
    pub fn digest(&self, msg: &[u8]) -> Vec<u8> {
        if self.md == ffi::MD_SHA384 { sha384(msg).to_vec() } else { sha256(msg).to_vec() }
    }

    /// HMAC with that digest.
    pub fn hmac(&self, key: &[u8], msg: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; self.size];
        hmac(self.md, key, msg, &mut out);
        out
    }
}

/// An `mbedtls_ecp_point`, initialised at birth and freed at drop.
pub struct Point(Box<PointBuf>);

impl Point {
    fn new() -> Point {
        let mut b = PointBuf::boxed();
        // SAFETY: b is a zeroed buffer larger than mbedtls_ecp_point.
        unsafe { ffi::mbedtls_ecp_point_init(b.ptr()) };
        Point(b)
    }
    fn ptr(&mut self) -> *mut c_void {
        self.0.ptr()
    }
    fn cptr(&self) -> *const c_void {
        self.0.0.as_ptr().cast()
    }
}

impl Drop for Point {
    fn drop(&mut self) {
        // SAFETY: self was initialised and is freed once.
        unsafe { ffi::mbedtls_ecp_point_free(self.ptr()) };
    }
}

/// An `mbedtls_ecp_group`, initialised at birth and freed at drop.
pub struct Group(Box<GroupBuf>);

impl Group {
    fn empty() -> Group {
        let mut b = GroupBuf::boxed();
        // SAFETY: b is a zeroed buffer larger than mbedtls_ecp_group.
        unsafe { ffi::mbedtls_ecp_group_init(b.ptr()) };
        Group(b)
    }

    /// The group of a curve.
    pub fn of(curve: &Curve) -> Option<Group> {
        let mut g = Group::empty();
        // SAFETY: g is an initialised group.
        let r = unsafe { ffi::mbedtls_ecp_group_load(g.ptr(), curve.id) };
        if r == 0 { Some(g) } else { None }
    }

    fn ptr(&mut self) -> *mut c_void {
        self.0.ptr()
    }
    fn cptr(&self) -> *const c_void {
        self.0.0.as_ptr().cast()
    }

    /// A public key from its uncompressed SEC1 form, checked to be a point of the curve with coordinates below p
    /// (what Zig's `PublicKey.fromSec1` checks); None otherwise.
    pub fn point(&self, sec1: &[u8]) -> Option<Point> {
        let mut q = Point::new();
        // SAFETY: self is a loaded group, q an initialised point, sec1 its length.
        let r = unsafe { ffi::mbedtls_ecp_point_read_binary(self.cptr(), q.ptr(), sec1.as_ptr(), sec1.len()) };
        if r != 0 {
            return None;
        }
        // SAFETY: as above.
        let r = unsafe { ffi::mbedtls_ecp_check_pubkey(self.cptr(), q.cptr()) };
        if r == 0 { Some(q) } else { None }
    }

    /// m * P, uncompressed SEC1; None when m is not in [1, n-1] or the generator failed.
    fn mul(&mut self, m: &Mpi, p: &Point) -> Option<Vec<u8>> {
        let mut r = Point::new();
        let mut g = rng()?;
        let rng = g.as_mut()?;
        let p_rng = rng.p_rng();
        // SAFETY: self is a loaded group, r an initialised output point, m an initialised mpi, p a checked point; the
        // generator (held locked for the call) blinds the multiplication.
        let ret = unsafe { ffi::mbedtls_ecp_mul(self.ptr(), r.ptr(), m.cptr(), p.cptr(), Rng::f_rng(), p_rng) };
        if ret != 0 {
            return None;
        }
        self.write(&r)
    }

    /// m * G, uncompressed SEC1; `curve` is the one this group was loaded from.
    pub fn mul_base(&mut self, m: &Mpi, curve: &Curve) -> Option<Vec<u8>> {
        let g = self.point(curve.g)?;
        self.mul(m, &g)
    }

    fn write(&self, p: &Point) -> Option<Vec<u8>> {
        // 0x04 and two coordinates of at most 66 bytes, the largest of Mbed TLS's curves
        let mut out = vec![0u8; 133];
        let mut olen = 0usize;
        // SAFETY: self is a loaded group, p an initialised point, out 133 bytes.
        let r = unsafe {
            ffi::mbedtls_ecp_point_write_binary(
                self.cptr(),
                p.cptr(),
                ffi::ECP_PF_UNCOMPRESSED,
                &mut olen,
                out.as_mut_ptr(),
                out.len(),
            )
        };
        if r != 0 {
            return None;
        }
        out.truncate(olen);
        Some(out)
    }

    /// ECDSA verification of a hash: r and s in [1, n-1], and x(u1 G + u2 Q) mod n = r.
    pub fn ecdsa_verify(&mut self, hash: &[u8], q: &Point, r: &[u8], s: &[u8]) -> bool {
        let (Some(rm), Some(sm)) = (Mpi::from_be(r), Mpi::from_be(s)) else { return false };
        // SAFETY: self is a loaded group; hash its length; q a checked point; rm and sm initialised mpi.
        let ret = unsafe { ffi::mbedtls_ecdsa_verify(self.ptr(), hash.as_ptr(), hash.len(), q.cptr(), rm.cptr(), sm.cptr()) };
        ret == 0
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // SAFETY: self was initialised and is freed once.
        unsafe { ffi::mbedtls_ecp_group_free(self.ptr()) };
    }
}

// ---- keys and certificates ------------------------------------------------------------------------------------------

/// An `mbedtls_pk_context`, initialised at birth and freed at drop. Boxed: Mbed TLS may keep its address.
pub struct Pk(Box<ffi::PkContext>);

impl Pk {
    pub fn new() -> Pk {
        let mut b = Box::new(ffi::PkContext { pk_info: std::ptr::null(), pk_ctx: std::ptr::null_mut(), _rest: [0; 32] });
        // SAFETY: b is a zeroed mbedtls_pk_context.
        unsafe { ffi::mbedtls_pk_init(&mut *b) };
        Pk(b)
    }

    pub fn ctx(&mut self) -> *mut ffi::PkContext {
        &mut *self.0
    }

    pub fn kind(&self) -> i32 {
        // SAFETY: self is an initialised pk context.
        unsafe { ffi::mbedtls_pk_get_type(&*self.0) }
    }

    /// What the inline `mbedtls_pk_rsa` answers: the RSA context of an RSA key, else null.
    pub fn rsa(&self) -> *mut c_void {
        if self.kind() == ffi::PK_RSA { self.0.pk_ctx } else { std::ptr::null_mut() }
    }
}

impl Default for Pk {
    fn default() -> Self {
        Pk::new()
    }
}

impl Drop for Pk {
    fn drop(&mut self) {
        // SAFETY: self was initialised and is freed once.
        unsafe { ffi::mbedtls_pk_free(&mut *self.0) };
    }
}

/// The modulus and exponent of an RSA context, big-endian without leading zeros.
pub fn rsa_export(rsa: *const c_void) -> Option<(Vec<u8>, Vec<u8>)> {
    if rsa.is_null() {
        return None;
    }
    let mut n = Mpi::new();
    let mut e = Mpi::new();
    // SAFETY: rsa is the live RSA context of a pk context the caller holds; n and e are initialised outputs; the other
    // parts are not asked for (null).
    let r = unsafe {
        ffi::mbedtls_rsa_export(
            rsa,
            n.ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            e.ptr(),
        )
    };
    if r != 0 {
        return None;
    }
    Some((n.to_be_min()?, e.to_be_min()?))
}

/// The public point of an EC key, uncompressed SEC1, with the length Mbed TLS writes (65 for P-256, 97 for P-384).
pub fn ec_public(ec: *const c_void) -> Option<Vec<u8>> {
    if ec.is_null() {
        return None;
    }
    let mut grp = Group::empty();
    let mut q = Point::new();
    // SAFETY: ec is the live EC key pair of a pk context the caller holds; grp and q are initialised outputs; d is not
    // asked for (null).
    let r = unsafe { ffi::mbedtls_ecp_export(ec, grp.ptr(), std::ptr::null_mut(), q.ptr()) };
    if r != 0 {
        return None;
    }
    let mut out = vec![0u8; 256];
    let mut olen = 0usize;
    // SAFETY: grp and q were filled above; out is 256 bytes.
    let r = unsafe {
        ffi::mbedtls_ecp_point_write_binary(grp.cptr(), q.cptr(), ffi::ECP_PF_UNCOMPRESSED, &mut olen, out.as_mut_ptr(), out.len())
    };
    if r != 0 {
        return None;
    }
    out.truncate(olen);
    Some(out)
}
