//! SHA-256 (FIPS 180-4), the digest of the ledger's chain: crypto.zig's crypto_sha256, lowercase hex. The shared
//! crate's (SHA256-SHARED-01, engine/rust/sha256).

/// The digest of `data`.
pub fn digest(data: &[u8]) -> [u8; 32] {
    stz_sha256::digest(data)
}

/// The digest as 64 lowercase hex characters.
pub fn hex(data: &[u8]) -> [u8; 64] {
    let mut out = [0u8; 64];
    out.copy_from_slice(stz_sha256::hex(&digest(data)).as_bytes());
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn fips_examples() {
        assert_eq!(&super::hex(b"abc"), b"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(&super::hex(b""), b"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(
            &super::hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            b"248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }
}
