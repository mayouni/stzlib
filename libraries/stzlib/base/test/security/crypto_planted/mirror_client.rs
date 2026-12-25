pub fn verify_index(root: &[u8], body: &[u8], sig: &[u8]) -> bool {
    let alg = &ring::signature::ECDSA_P256_SHA256_ASN1;
    UnparsedPublicKey::new(alg, root).verify(body, sig).is_ok()
}

pub fn client(roots: RootCertStore) -> Client {
    let cfg = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    Client::new("https://mirror.example.com", cfg)
}

pub fn cache_name(url: &str) -> String {
    let base = "https://mirror.example.com/"; let h = blake3::hash(url.as_bytes());
    format!("{base}{h}")
}

pub fn old_key(rng: &mut OsRng) -> rsa::RsaPrivateKey {
    rsa::RsaPrivateKey::new(rng, 2048).unwrap()
}
