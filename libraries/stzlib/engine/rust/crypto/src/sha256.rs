//! The group's SHA-256 and PBKDF2 are the shared crate's (SHA256-SHARED-01, engine/rust/sha256); the tests below hold
//! it to Mbed TLS, the group's own reference.

pub use stz_sha256::pbkdf2_hmac_sha256;

#[cfg(test)]
mod tests {
    use stz_sha256::{digest, pbkdf2_hmac_sha256};

    fn bytes(n: usize, seed: u8) -> Vec<u8> {
        (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
    }

    #[test]
    fn digest_is_mbed_tls_at_every_length_around_the_blocks() {
        for n in 0..300 {
            let d = bytes(n, 7);
            assert_eq!(digest(&d), crate::mbed::sha256(&d), "length {n}");
        }
    }

    #[test]
    fn pbkdf2_is_mbed_tls() {
        for &pl in &[0usize, 1, 31, 32, 63, 64, 65, 100] {
            for &sl in &[0usize, 1, 16, 55, 56, 64, 100] {
                for &r in &[1u32, 2, 3, 1000] {
                    for &dl in &[1usize, 16, 32, 33, 64] {
                        let (pw, salt) = (bytes(pl, 3), bytes(sl, 9));
                        let mut a = vec![0u8; dl];
                        let mut b = vec![0u8; dl];
                        pbkdf2_hmac_sha256(&pw, &salt, r, &mut a);
                        crate::mbed::pbkdf2_sha256(&pw, &salt, r, &mut b);
                        assert_eq!(a, b, "pw {pl} salt {sl} rounds {r} length {dl}");
                    }
                }
            }
        }
    }
}
