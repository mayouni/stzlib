//! X.509 certificates and RSA keys over Mbed TLS: engine/src/x509.zig, ported function by function. The certificate
//! parser is Mbed TLS's, as in the Zig; nothing of ASN.1 is read by hand.
//!
//! Where it is not the Zig: a subject longer than 511 characters is described whole (Zig's buffer emptied the
//! answer). The input limits are kept: a certificate of more than 16,384 base64 characters or 8,192 bytes of DER, and
//! a PEM key of more than 8,191 bytes, are unreadable as there.

use crate::codec;
use crate::crypto::wipe;
use crate::ffi;
use crate::mbed::{self, Pk, Rng};
use std::ffi::c_int;

/// PEM ("-----BEGIN CERTIFICATE-----...") or the bare base64 DER of SAML metadata and JWKS x5c -> the DER bytes.
fn to_der(src: &[u8]) -> Option<Vec<u8>> {
    let mut body = src;
    if let Some(b) = crate::xml::find_from(src, 0, b"-----BEGIN") {
        let after = src[b..].iter().position(|c| *c == b'\n').map(|p| p + b)?;
        let end = crate::xml::find_from(src, after, b"-----END")?;
        body = &src[after..end];
    }
    let clean: Vec<u8> = body.iter().copied().filter(|c| !crate::xml::is_space(*c)).collect();
    if clean.len() > 16384 || clean.is_empty() {
        return None;
    }
    if clean.len() % 4 != 0 {
        return None;
    }
    let mut size = clean.len() / 4 * 3;
    if clean.last() == Some(&b'=') {
        size -= 1;
    }
    if clean.len() >= 2 && clean[clean.len() - 2] == b'=' {
        size -= 1;
    }
    if size > 8192 {
        return None;
    }
    codec::std_decode(&clean)
}

/// A parsed certificate, freed at drop.
struct Crt(Box<ffi::X509Crt>);

impl Crt {
    fn parse(der: &[u8]) -> Option<Crt> {
        let mut c = Crt(ffi::X509Crt::boxed());
        // SAFETY: c is a zeroed mbedtls_x509_crt with room past its end.
        unsafe { ffi::mbedtls_x509_crt_init(&mut *c.0) };
        // SAFETY: c is initialised; der is its length; Mbed TLS copies the bytes it keeps.
        let r = unsafe { ffi::mbedtls_x509_crt_parse_der(&mut *c.0, der.as_ptr(), der.len()) };
        if r == 0 { Some(c) } else { None }
    }
}

impl Drop for Crt {
    fn drop(&mut self) {
        // SAFETY: self was initialised and is freed once.
        unsafe { ffi::mbedtls_x509_crt_free(&mut *self.0) };
    }
}

fn pk_kind(pk: &ffi::PkContext) -> c_int {
    // SAFETY: pk is the pk context of a parsed certificate.
    unsafe { ffi::mbedtls_pk_get_type(pk) }
}

/// A certificate -> "RSA|n|e" or "EC|x|y" (base64url); "" when it does not parse or the key is not RSA, P-256
/// or P-384.
pub fn certificate_key(cert: &[u8]) -> Vec<u8> {
    let Some(der) = to_der(cert) else { return Vec::new() };
    let Some(crt) = Crt::parse(&der) else { return Vec::new() };
    let pk = &crt.0.pk;
    let kind = pk_kind(pk);
    if kind == ffi::PK_RSA {
        let Some((n, e)) = mbed::rsa_export(pk.pk_ctx) else { return Vec::new() };
        if n.is_empty() || n.len() > 1024 || e.is_empty() || e.len() > 64 {
            return Vec::new();
        }
        return format!("RSA|{}|{}", codec::url_encode(&n), codec::url_encode(&e)).into_bytes();
    }
    if kind == ffi::PK_ECKEY || kind == ffi::PK_ECDSA {
        let Some(pt) = mbed::ec_public(pk.pk_ctx) else { return Vec::new() };
        // P-256 (0x04 + 32 + 32) or P-384 (0x04 + 48 + 48); the length tells a verifier which
        if !matches!(pt.len(), 65 | 97) || pt[0] != 0x04 {
            return Vec::new();
        }
        let (x, y) = pt[1..].split_at((pt.len() - 1) / 2);
        return format!("EC|{}|{}", codec::url_encode(x), codec::url_encode(y)).into_bytes();
    }
    Vec::new()
}

/// The certificate's SHA-256 fingerprint, hex: what a caller pins.
pub fn certificate_fingerprint(cert: &[u8]) -> Vec<u8> {
    match to_der(cert) {
        Some(der) => codec::hex(&mbed::sha256(&der)),
        None => Vec::new(),
    }
}

fn unsigned(v: c_int) -> u32 {
    u32::try_from(v).unwrap_or(0)
}

/// "subject|notBefore|notAfter", the times as YYYY-MM-DDThh:mm:ssZ.
pub fn certificate_describe(cert: &[u8]) -> Vec<u8> {
    let Some(der) = to_der(cert) else { return Vec::new() };
    let Some(crt) = Crt::parse(&der) else { return Vec::new() };
    let mut size = 512usize;
    let subject = loop {
        let mut buf = vec![0u8; size];
        // SAFETY: buf is size bytes; the subject is the parsed certificate's, alive while crt is.
        let n = unsafe { ffi::mbedtls_x509_dn_gets(buf.as_mut_ptr().cast(), buf.len(), &crt.0.subject) };
        if n >= 0 {
            buf.truncate(usize::try_from(n).unwrap_or(0));
            break buf;
        }
        if n != ffi::ERR_X509_BUFFER_TOO_SMALL || size >= 1 << 20 {
            return Vec::new();
        }
        size *= 4;
    };
    let (f, t) = (&crt.0.valid_from, &crt.0.valid_to);
    let times = format!(
        "|{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z|{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        unsigned(f.year),
        unsigned(f.mon),
        unsigned(f.day),
        unsigned(f.hour),
        unsigned(f.min),
        unsigned(f.sec),
        unsigned(t.year),
        unsigned(t.mon),
        unsigned(t.day),
        unsigned(t.hour),
        unsigned(t.min),
        unsigned(t.sec)
    );
    let mut out = subject;
    out.extend_from_slice(times.as_bytes());
    out
}

/// A private key from its PEM (Mbed TLS wants it with a closing NUL); None when it does not parse.
fn parse_private_key(pem: &[u8]) -> Option<Pk> {
    if pem.len() + 1 > 8192 {
        return None;
    }
    let mut z = pem.to_vec();
    z.push(0);
    let mut pk = Pk::new();
    let mut g = mbed::rng()?;
    let rng = g.as_mut()?;
    let p_rng = rng.p_rng();
    // SAFETY: pk is initialised; z is the PEM with its closing NUL, its length counting the NUL; no password; the
    // generator is held locked for the call.
    let r = unsafe {
        ffi::mbedtls_pk_parse_key(pk.ctx(), z.as_ptr(), z.len(), std::ptr::null(), 0, Rng::f_rng(), p_rng)
    };
    wipe(&mut z);
    if r == 0 { Some(pk) } else { None }
}

fn public_parts(pk: &Pk) -> Option<String> {
    let (n, e) = mbed::rsa_export(pk.rsa())?;
    if n.is_empty() || n.len() > 1024 || e.is_empty() || e.len() > 64 {
        return None;
    }
    Some(format!("{}|{}", codec::url_encode(&n), codec::url_encode(&e)))
}

/// A new RSA key of 2048 to 4096 bits -> "privateKeyPem|n|e" (n, e base64url); "" for other sizes.
pub fn rsa_keypair(bits: u32) -> Vec<u8> {
    if !(2048..=4096).contains(&bits) {
        return Vec::new();
    }
    let mut pk = Pk::new();
    {
        let Some(mut g) = mbed::rng() else { return Vec::new() };
        let Some(rng) = g.as_mut() else { return Vec::new() };
        let p_rng = rng.p_rng();
        // SAFETY: a lookup in Mbed TLS's static table of key kinds.
        let info = unsafe { ffi::mbedtls_pk_info_from_type(ffi::PK_RSA) };
        // SAFETY: pk is initialised; info is the RSA kind.
        if info.is_null() || unsafe { ffi::mbedtls_pk_setup(pk.ctx(), info) } != 0 {
            return Vec::new();
        }
        // SAFETY: pk.rsa() is the RSA context the setup just made; the generator is held locked for the call.
        let r = unsafe { ffi::mbedtls_rsa_gen_key(pk.rsa(), Rng::f_rng(), p_rng, bits, 65537) };
        if r != 0 {
            return Vec::new();
        }
    }
    let mut pem = vec![0u8; 16384];
    // SAFETY: pk holds a complete key; pem is its length.
    let r = unsafe { ffi::mbedtls_pk_write_key_pem(pk.ctx(), pem.as_mut_ptr(), pem.len()) };
    if r != 0 {
        return Vec::new();
    }
    let Some(plen) = pem.iter().position(|c| *c == 0) else { return Vec::new() };
    pem.truncate(plen);
    let Some(parts) = public_parts(&pk) else { return Vec::new() };
    pem.push(b'|');
    pem.extend_from_slice(parts.as_bytes());
    pem
}

/// A private-key PEM -> its public parts "n|e" (base64url); "" when it is not an RSA key.
pub fn rsa_public_key(pem: &[u8]) -> Vec<u8> {
    let Some(pk) = parse_private_key(pem) else { return Vec::new() };
    if pk.kind() != ffi::PK_RSA {
        return Vec::new();
    }
    public_parts(&pk).map(String::into_bytes).unwrap_or_default()
}

/// RS256: SHA-256(msg) signed RSASSA-PKCS1-v1_5 under a PEM private key, base64url; "" when it is not an RSA key.
pub fn rsa_sign(msg: &[u8], pem: &[u8]) -> Vec<u8> {
    let Some(mut pk) = parse_private_key(pem) else { return Vec::new() };
    if pk.kind() != ffi::PK_RSA {
        return Vec::new();
    }
    let hash = mbed::sha256(msg);
    let mut sig = vec![0u8; 1024];
    let mut olen = 0usize;
    let Some(mut g) = mbed::rng() else { return Vec::new() };
    let Some(rng) = g.as_mut() else { return Vec::new() };
    let p_rng = rng.p_rng();
    // SAFETY: pk holds a parsed RSA key; hash is 32 bytes; sig is 1,024 bytes (an RSA signature of up to 8,192 bits);
    // the generator, held locked for the call, blinds the private operation.
    let r = unsafe {
        ffi::mbedtls_pk_sign(
            pk.ctx(),
            ffi::MD_SHA256,
            hash.as_ptr(),
            hash.len(),
            sig.as_mut_ptr(),
            sig.len(),
            &mut olen,
            Rng::f_rng(),
            p_rng,
        )
    };
    if r != 0 {
        return Vec::new();
    }
    sig.truncate(olen);
    codec::url_encode(&sig).into_bytes()
}

