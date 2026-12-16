//! SHA-256 (FIPS 180-4), for a model file checked against its recorded digest: model_digest.zig hashes the file with Zig's
//! `std.crypto.hash.sha2.Sha256` while it reads it. The shared crate's (SHA256-SHARED-01,
//! engine/rust/sha256), which runs the processor's SHA instructions when it has them, as Zig's does.

pub use stz_sha256::{Sha256, hex};

#[cfg(test)]
mod tests {
    use super::{Sha256, hex};

    fn of(data: &[u8]) -> String {
        let mut h = Sha256::new();
        h.update(data);
        hex(&h.finish())
    }

    #[test]
    fn the_standard_vectors() {
        assert_eq!(of(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(of(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            of(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        let mut h = Sha256::new();
        for _ in 0..1000 {
            h.update(&[b'a'; 1000]);
        }
        assert_eq!(hex(&h.finish()), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
    }
}
