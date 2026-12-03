//! XChaCha20-Poly1305 (draft-irtf-cfrg-xchacha-03 over RFC 8439), sealing data at rest as crypto.zig seals it: the key
//! as 64 hex characters, a random 24-byte nonce per seal, and the blob nonce(24) || ciphertext || tag(16) as hex.
//! HChaCha20 is written here; ChaCha20 and Poly1305 are Mbed TLS's.

use crate::codec;
use crate::mbed;

/// The nonce and the tag: what a sealed blob adds to the plaintext.
pub const OVERHEAD: usize = 24 + 16;

fn quarter(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn word(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// HChaCha20: the subkey of a 32-byte key and the first 16 bytes of the nonce.
pub fn hchacha20(key: &[u8; 32], n16: &[u8]) -> [u8; 32] {
    let mut s = [0u32; 16];
    s[..4].copy_from_slice(&[0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574]);
    for i in 0..8 {
        s[4 + i] = word(&key[i * 4..]);
    }
    for i in 0..4 {
        s[12 + i] = word(&n16[i * 4..]);
    }
    for _ in 0..10 {
        quarter(&mut s, 0, 4, 8, 12);
        quarter(&mut s, 1, 5, 9, 13);
        quarter(&mut s, 2, 6, 10, 14);
        quarter(&mut s, 3, 7, 11, 15);
        quarter(&mut s, 0, 5, 10, 15);
        quarter(&mut s, 1, 6, 11, 12);
        quarter(&mut s, 2, 7, 8, 13);
        quarter(&mut s, 3, 4, 9, 14);
    }
    let mut out = [0u8; 32];
    for (i, w) in s[..4].iter().chain(&s[12..]).enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    out
}

/// The subkey, the 12-byte nonce of the inner ChaCha20-Poly1305, and its one-time Poly1305 key.
fn extend(key: &[u8; 32], nonce: &[u8]) -> ([u8; 32], [u8; 12], [u8; 32]) {
    let sub = hchacha20(key, &nonce[..16]);
    let mut n12 = [0u8; 12];
    n12[4..].copy_from_slice(&nonce[16..24]);
    let mut otk = [0u8; 32];
    otk.copy_from_slice(&mbed::chacha20(&sub, &n12, 0, &[0u8; 32]));
    (sub, n12, otk)
}

fn tag(otk: &[u8; 32], aad: &[u8], ct: &[u8]) -> [u8; 16] {
    let pad = |n: usize| (16 - n % 16) % 16;
    let mut mac_data = Vec::with_capacity(aad.len() + ct.len() + 48);
    mac_data.extend_from_slice(aad);
    mac_data.resize(mac_data.len() + pad(aad.len()), 0);
    mac_data.extend_from_slice(ct);
    mac_data.resize(mac_data.len() + pad(ct.len()), 0);
    mac_data.extend_from_slice(&u64::try_from(aad.len()).unwrap_or(u64::MAX).to_le_bytes());
    mac_data.extend_from_slice(&u64::try_from(ct.len()).unwrap_or(u64::MAX).to_le_bytes());
    mbed::poly1305(otk, &mac_data)
}

/// The 32-byte key of 64 hex characters; None for any other text.
fn key_from_hex(key_hex: &[u8]) -> Option<[u8; 32]> {
    if key_hex.len() != 64 {
        return None;
    }
    let mut key = [0u8; 32];
    key.copy_from_slice(&codec::unhex(key_hex)?);
    Some(key)
}

/// Seals `pt` under the key, binding `aad`: the hex blob. Refused for a key that is not 64 hex characters.
pub fn seal(key_hex: &[u8], pt: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    let Some(mut key) = key_from_hex(key_hex) else {
        return Err(String::from("seal: the key must be 64 hex characters (32 bytes) -- see StzNewSealKey()"));
    };
    let nonce = mbed::random_bytes(24).ok_or_else(|| String::from("seal: failed"))?;
    let (mut sub, n12, mut otk) = extend(&key, &nonce);
    let ct = mbed::chacha20(&sub, &n12, 1, pt);
    let t = tag(&otk, aad, &ct);
    wipe(&mut key);
    wipe(&mut sub);
    wipe(&mut otk);
    let mut raw = nonce;
    raw.extend_from_slice(&ct);
    raw.extend_from_slice(&t);
    Ok(codec::hex(&raw))
}

/// Opens a hex blob made by `seal`: the plaintext. Refused when the key, the data or the aad do not match (nothing
/// is answered then), for a key that is not 64 hex characters, and for a text that is not a sealed blob.
pub fn open(key_hex: &[u8], blob_hex: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    let Some(mut key) = key_from_hex(key_hex) else {
        return Err(String::from("open: the key must be 64 hex characters (32 bytes)"));
    };
    let not_blob = || String::from("open: not a sealed blob");
    if blob_hex.len() % 2 != 0 || blob_hex.len() / 2 < OVERHEAD {
        wipe(&mut key);
        return Err(not_blob());
    }
    let Some(raw) = codec::unhex(blob_hex) else {
        wipe(&mut key);
        return Err(not_blob());
    };
    let (nonce, rest) = raw.split_at(24);
    let (ct, t) = rest.split_at(rest.len() - 16);
    let (mut sub, n12, mut otk) = extend(&key, nonce);
    let want = tag(&otk, aad, ct);
    wipe(&mut key);
    wipe(&mut otk);
    if crate::crypto::const_equal(&want, t) != 1 {
        wipe(&mut sub);
        return Err(String::from("open: refused -- wrong key, or the sealed data was altered"));
    }
    let pt = mbed::chacha20(&sub, &n12, 1, ct);
    wipe(&mut sub);
    Ok(pt)
}

/// Zeroes a key's bytes (std.crypto.secureZero).
fn wipe(b: &mut [u8]) {
    b.fill(0);
    std::hint::black_box(b);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_the_draft_vector() {
        // draft-irtf-cfrg-xchacha-03 2.2.1 and A.3.1
        let k: [u8; 32] = core::array::from_fn(|i| u8::try_from(i).unwrap());
        let n = codec::unhex(b"000000090000004a0000000031415927").unwrap();
        assert_eq!(codec::hex(&hchacha20(&k, &n)), b"82413b4227b27bfed30e42508a877d73a0f9e4d58a74a853c12ec41326d3ecdc");
        let key = b"808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f";
        let blob = b"404142434445464748494a4b4c4d4e4f5051525354555657bd6d179d3e83d43b9576579493c0e939572a1700252bfaccbed2902c21396cbb731c7f1b0b4aa6440bf3a82f4eda7e39ae64c6708c54c216cb96b72e1213b4522f8c9ba40db5d945b11b69b982c1bb9e3f3fac2bc369488f76b2383565d3fff921f9664c97637da9768812f615c68b13b52ec0875924c1c7987947deafd8780acf49";
        let aad = codec::unhex(b"50515253c0c1c2c3c4c5c6c7").unwrap();
        let pt = open(key, blob, &aad).unwrap();
        assert!(pt.starts_with(b"Ladies and Gentlemen"));
        let sealed = seal(key, b"attack at dawn", b"store:a").unwrap();
        assert_eq!(sealed.len(), (14 + OVERHEAD) * 2);
        assert_eq!(open(key, &sealed, b"store:a").unwrap(), b"attack at dawn");
        assert!(open(key, &sealed, b"store:b").is_err());
    }
}
