//! WebAuthn (passkeys): engine/src/webauthn.zig, ported function by function -- the CBOR reader for COSE keys and
//! attestation objects, authenticator data, DER signatures, the verification of an assertion, and the virtual
//! authenticator that makes real credentials and assertions with a P-256 key.
//!
//! Where it is not the Zig: a record is answered whole (Zig wrote into a 4,096-byte buffer with no bound, and a
//! credential id past 768 bytes, or an RSA signature past 768 bytes, stopped the host); the input buffers (an
//! attestation object of 4,096 bytes, authenticator data of 2,048, client data of 4,096, a signature of 1,024) are
//! kept, and a longer input is malformed (-1 or "") as there; a CBOR length past the input, or an integer past i64,
//! is malformed, where the Zig's arithmetic overflowed and stopped the host. Kept as the Zig reads it: a map key that
//! is not a text (an attestation object) or not an integer (a COSE key) is skipped with the item after it.

use crate::codec;
use crate::crypto;
use crate::mbed;

/// The minimal CBOR reader of webauthn.zig: only what COSE and WebAuthn use.
struct Cbor<'a> {
    b: &'a [u8],
    i: usize,
}

struct Head {
    mt: u8,
    arg: u64,
}

impl<'a> Cbor<'a> {
    fn byte(&mut self) -> Option<u8> {
        let c = *self.b.get(self.i)?;
        self.i += 1;
        Some(c)
    }

    fn head(&mut self) -> Option<Head> {
        let ib = self.byte()?;
        let mt = ib >> 5;
        let ai = ib & 0x1f;
        let arg = match ai {
            0..=23 => u64::from(ai),
            24 => u64::from(self.byte()?),
            25 => (u64::from(self.byte()?) << 8) | u64::from(self.byte()?),
            26 | 27 => {
                let n = if ai == 26 { 4 } else { 8 };
                let mut v: u64 = 0;
                for _ in 0..n {
                    v = (v << 8) | u64::from(self.byte()?);
                }
                v
            }
            _ => return None,
        };
        Some(Head { mt, arg })
    }

    fn bytes_of(&mut self, n: u64) -> Option<&'a [u8]> {
        let n = usize::try_from(n).ok()?;
        let end = self.i.checked_add(n)?;
        if end > self.b.len() {
            return None;
        }
        let s = &self.b[self.i..end];
        self.i = end;
        Some(s)
    }

    /// Skips one complete item.
    fn skip(&mut self) -> bool {
        let Some(h) = self.head() else { return false };
        match h.mt {
            0 | 1 | 7 => true,
            2 | 3 => self.bytes_of(h.arg).is_some(),
            4 => (0..h.arg).all(|_| self.skip()),
            5 => (0..h.arg).all(|_| self.skip() && self.skip()),
            _ => false,
        }
    }
}

/// A COSE key's JWK pieces: kty 2 = EC2 (a = x, b = y), 3 = RSA (a = n, b = e).
struct CoseKey<'a> {
    kty: i64,
    a: &'a [u8],
    b: &'a [u8],
}

fn parse_cose_key(buf: &[u8]) -> Option<CoseKey<'_>> {
    let mut c = Cbor { b: buf, i: 0 };
    let h = c.head()?;
    if h.mt != 5 {
        return None;
    }
    let mut out = CoseKey { kty: 0, a: &buf[..0], b: &buf[..0] };
    for _ in 0..h.arg {
        let kh = c.head()?;
        let key: i64 = if kh.mt == 0 {
            i64::try_from(kh.arg).ok()?
        } else if kh.mt == 1 {
            -1 - i64::try_from(kh.arg).ok()?
        } else {
            // a label that is no integer: its value is skipped
            if !c.skip() {
                return None;
            }
            continue;
        };
        match key {
            1 => {
                let vh = c.head()?;
                if vh.mt != 0 {
                    return None;
                }
                out.kty = i64::try_from(vh.arg).ok()?;
            }
            -1 => {
                let vh = c.head()?;
                if vh.mt == 2 {
                    out.a = c.bytes_of(vh.arg)?; // an RSA modulus
                } else if vh.mt != 0 && vh.mt != 1 {
                    return None; // an EC curve is an integer, ignored
                }
            }
            -2 => {
                let vh = c.head()?;
                if vh.mt != 2 {
                    return None;
                }
                let v = c.bytes_of(vh.arg)?;
                if out.kty == 3 {
                    out.b = v;
                } else {
                    out.a = v;
                }
            }
            -3 => {
                let vh = c.head()?;
                if vh.mt != 2 {
                    return None;
                }
                out.b = c.bytes_of(vh.arg)?;
            }
            _ => {
                if !c.skip() {
                    return None;
                }
            }
        }
    }
    if out.kty == 0 {
        return None;
    }
    Some(out)
}

struct AuthData<'a> {
    flags: u8,
    sign_count: u32,
    cred_id: &'a [u8],
    cose: &'a [u8],
}

/// rpIdHash(32) flags(1) signCount(4), then with the AT flag aaguid(16) credIdLen(2) credId coseKey.
fn parse_auth_data(b: &[u8]) -> Option<AuthData<'_>> {
    if b.len() < 37 {
        return None;
    }
    let mut ad = AuthData {
        flags: b[32],
        sign_count: u32::from_be_bytes([b[33], b[34], b[35], b[36]]),
        cred_id: &b[..0],
        cose: &b[..0],
    };
    if ad.flags & 0x40 != 0 {
        if b.len() < 55 {
            return None;
        }
        let id_len = usize::from(u16::from_be_bytes([b[53], b[54]]));
        if b.len() < 55 + id_len {
            return None;
        }
        ad.cred_id = &b[55..55 + id_len];
        ad.cose = &b[55 + id_len..];
    }
    Some(ad)
}

/// ASN.1 DER {r, s} -> the raw 64-byte r||s.
fn der_to_raw(der: &[u8]) -> Option<[u8; 64]> {
    if der.len() < 8 || der[0] != 0x30 {
        return None;
    }
    let mut i: usize = 1;
    if der[i] & 0x80 != 0 {
        i += usize::from(der[i] & 0x7f) + 1;
    } else {
        i += 1;
    }
    let mut out = [0u8; 64];
    for half in 0..2 {
        if i + 2 > der.len() || der[i] != 0x02 {
            return None;
        }
        let l = usize::from(der[i + 1]);
        i += 2;
        if i + l > der.len() || l == 0 || l > 33 {
            return None;
        }
        let mut v = &der[i..i + l];
        i += l;
        while let Some((&0, rest)) = v.split_first() {
            v = rest;
        }
        if v.len() > 32 {
            return None;
        }
        let base = half * 32;
        out[base + 32 - v.len()..base + 32].copy_from_slice(v);
    }
    Some(out)
}

/// An attestation object -> "credId|kty|k1|k2|signCount|flags", kty "EC" (k1 x, k2 y) or "RSA" (k1 n, k2 e); "" when
/// it is not one.
pub fn parse_attestation(att_b64: &[u8]) -> Vec<u8> {
    let Some(att) = codec::url_decode_capped(att_b64, 4096) else { return Vec::new() };
    let mut c = Cbor { b: &att, i: 0 };
    let Some(h) = c.head() else { return Vec::new() };
    if h.mt != 5 {
        return Vec::new();
    }
    let mut auth: &[u8] = &[];
    for _ in 0..h.arg {
        let Some(kh) = c.head() else { return Vec::new() };
        if kh.mt != 3 {
            if !c.skip() || !c.skip() {
                return Vec::new();
            }
            continue;
        }
        let Some(key) = c.bytes_of(kh.arg) else { return Vec::new() };
        if key == b"authData" {
            let Some(vh) = c.head() else { return Vec::new() };
            if vh.mt != 2 {
                return Vec::new();
            }
            let Some(v) = c.bytes_of(vh.arg) else { return Vec::new() };
            auth = v;
        } else if !c.skip() {
            return Vec::new();
        }
    }
    if auth.is_empty() {
        return Vec::new();
    }
    let Some(ad) = parse_auth_data(auth) else { return Vec::new() };
    if ad.cred_id.is_empty() {
        return Vec::new();
    }
    let Some(ck) = parse_cose_key(ad.cose) else { return Vec::new() };
    if ck.a.is_empty() || ck.b.is_empty() {
        return Vec::new();
    }
    let kty = if ck.kty == 3 { "RSA" } else { "EC" };
    format!(
        "{}|{}|{}|{}|{}|{}",
        codec::url_encode(ad.cred_id),
        kty,
        codec::url_encode(ck.a),
        codec::url_encode(ck.b),
        ad.sign_count,
        ad.flags
    )
    .into_bytes()
}

/// Verifies an assertion: the signature covers authData || SHA-256(clientDataJSON). kty "EC": (k1, k2) = (x, y), the
/// signature DER or raw r||s; "RSA": (n, e), the signature raw. 1 valid, 0 invalid, -1 malformed.
pub fn verify(auth_b64: &[u8], cdata_b64: &[u8], sig_b64: &[u8], kty: &[u8], k1: &[u8], k2: &[u8]) -> i32 {
    let Some(auth) = codec::url_decode_capped(auth_b64, 2048) else { return -1 };
    let Some(cdata) = codec::url_decode_capped(cdata_b64, 4096) else { return -1 };
    let Some(sig) = codec::url_decode_capped(sig_b64, 1024) else { return -1 };
    let mut signed = auth;
    signed.extend_from_slice(&mbed::sha256(&cdata));
    if kty == b"EC" {
        let raw = match <[u8; 64]>::try_from(sig.as_slice()) {
            Ok(r) => r,
            Err(_) => match der_to_raw(&sig) {
                Some(r) => r,
                None => return -1,
            },
        };
        let Some(x) = codec::url_decode_capped(k1, 64) else { return -1 };
        let Some(y) = codec::url_decode_capped(k2, 64) else { return -1 };
        if x.len() != 32 || y.len() != 32 {
            return -1;
        }
        crypto::verify_point(&signed, &raw, &x, &y)
    } else if kty == b"RSA" {
        crypto::verify_rs256(&signed, codec::url_encode(&sig).as_bytes(), k1, k2)
    } else {
        -1
    }
}

/// authenticatorData -> "flags|signCount".
pub fn parse_authdata(auth_b64: &[u8]) -> Vec<u8> {
    let Some(auth) = codec::url_decode_capped(auth_b64, 2048) else { return Vec::new() };
    let Some(ad) = parse_auth_data(&auth) else { return Vec::new() };
    format!("{}|{}", ad.flags, ad.sign_count).into_bytes()
}

fn cbor_text(out: &mut Vec<u8>, s: &[u8]) {
    out.push(0x60 | u8::try_from(s.len()).unwrap_or(0));
    out.extend_from_slice(s);
}

fn cbor_bytes(out: &mut Vec<u8>, s: &[u8]) {
    if s.len() < 24 {
        out.push(0x40 | u8::try_from(s.len()).unwrap_or(0));
    } else if s.len() < 256 {
        out.push(0x58);
        out.push(u8::try_from(s.len()).unwrap_or(0));
    } else {
        let n = u16::try_from(s.len()).unwrap_or(u16::MAX);
        out.push(0x59);
        out.extend_from_slice(&n.to_be_bytes());
    }
    out.extend_from_slice(s);
}

/// authenticatorData for a credential: with the AT flag, the zero aaguid, the id and the COSE key
/// {1:2, 3:-7, -1:1, -2:x, -3:y}.
fn build_auth_data(rp: &[u8], cred_id: &[u8], x: &[u8], y: &[u8], flags: u8, count: u32) -> Vec<u8> {
    let mut out = mbed::sha256(rp).to_vec();
    out.push(flags);
    out.extend_from_slice(&count.to_be_bytes());
    if flags & 0x40 != 0 {
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(&u16::try_from(cred_id.len()).unwrap_or(u16::MAX).to_be_bytes());
        out.extend_from_slice(cred_id);
        out.extend_from_slice(&[0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21]);
        cbor_bytes(&mut out, x);
        out.push(0x22);
        cbor_bytes(&mut out, y);
    }
    out
}

/// Creates a credential as a security key would: "attObj|privD|credId", base64url, deterministic from a 32-byte hex
/// seed ("" draws one).
pub fn make_credential(rp: &[u8], seed_hex: &[u8]) -> Vec<u8> {
    let Some(seed) = crypto::seed_from_hex(seed_hex) else { return Vec::new() };
    let Some((d, sec1)) = crypto::keypair_from_seed(&seed) else { return Vec::new() };
    let cred_id = &mbed::sha256(&sec1)[..16];
    let ad = build_auth_data(rp, cred_id, &sec1[1..33], &sec1[33..65], 0x45, 0);
    // attestationObject = {"fmt":"none","attStmt":{},"authData":<bytes>}
    let mut att = vec![0xa3];
    cbor_text(&mut att, b"fmt");
    cbor_text(&mut att, b"none");
    cbor_text(&mut att, b"attStmt");
    att.push(0xa0);
    cbor_text(&mut att, b"authData");
    cbor_bytes(&mut att, &ad);
    format!("{}|{}|{}", codec::url_encode(&att), codec::url_encode(&d), codec::url_encode(cred_id)).into_bytes()
}

/// Produces an assertion as the authenticator would: "authData|sig", base64url, the signature raw r||s.
pub fn make_assertion(rp: &[u8], cdata_b64: &[u8], d_b64: &[u8], count: u32) -> Vec<u8> {
    let Some(d) = codec::url_decode_capped(d_b64, 64) else { return Vec::new() };
    // a secret outside [1, n-1] signs nothing (the Zig's fromSecretKey or sign refuses it): sign_raw answers None
    let Ok(d) = <[u8; 32]>::try_from(d.as_slice()) else { return Vec::new() };
    let ad = build_auth_data(rp, &[], &[], &[], 0x05, count);
    let Some(cdata) = codec::url_decode_capped(cdata_b64, 4096) else { return Vec::new() };
    let mut msg = ad.clone();
    msg.extend_from_slice(&mbed::sha256(&cdata));
    let Some(sig) = crypto::sign_raw(&msg, &d) else { return Vec::new() };
    format!("{}|{}", codec::url_encode(&ad), codec::url_encode(&sig)).into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_der_signature() {
        let mut der = vec![0x30, 68, 0x02, 32];
        der.extend_from_slice(&[0x11; 32]);
        der.extend_from_slice(&[0x02, 32]);
        der.extend_from_slice(&[0x11; 32]);
        assert_eq!(der_to_raw(&der).unwrap(), [0x11; 64]);
    }
}
