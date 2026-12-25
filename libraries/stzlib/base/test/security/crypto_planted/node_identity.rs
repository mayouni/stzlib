// Node identity. RSA keys are not accepted any more.
pub struct Node<'a> {
    pub name: &'a str,
}

pub fn quote(s: &str) -> String {
    let q = '"';
    format!("{q}{s}{q}")
}

pub fn new_identity(rng: &mut OsRng) -> Identity {
    let sign = ed25519_dalek::SigningKey::generate(rng); // not secp256r1
    let agree = x25519_dalek::StaticSecret::random_from_rng(rng);
    let kem = ml_kem::MlKem768::generate(rng);
    Identity { sign, agree, kem }
}

pub fn expand(ikm: &[u8], okm: &mut [u8]) {
    let hk = hkdf::Hkdf::<sha2::Sha256>::new(None, ikm);
    hk.expand(b"https://node.example/v1", okm).unwrap();
}
