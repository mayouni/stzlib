//! The crypto guard's expected values, checked against the Rust functions directly (no seam, no Haro): the vectors are
//! read from guard/crypto_guard.haro itself, so these tests and the guard cannot drift apart.

use crate::{crypto, webauthn, x509, xml, xmldsig};

/// The literal of a one-line `$tName = '...'` or `$tName = "..."` of the guard.
fn g(name: &str) -> String {
    let src = include_str!("../../guard/crypto_guard.haro");
    let head = format!("${name} = ");
    let line = src.lines().find(|l| l.starts_with(&head)).unwrap_or_else(|| panic!("no {name} in the guard"));
    let rest = &line[head.len()..];
    let q = rest.chars().next().unwrap();
    let end = rest.rfind(q).unwrap();
    rest[1..end].to_string()
}

/// The same, of the ES384 guard.
fn g384(name: &str) -> String {
    let src = include_str!("../../guard/crypto_es384.haro");
    let head = format!("${name} = ");
    let line = src.lines().find(|l| l.starts_with(&head)).unwrap_or_else(|| panic!("no {name} in the ES384 guard"));
    line[head.len() + 1..line.trim_end().len() - 1].to_string()
}

fn part(rec: &str, n: usize) -> String {
    rec.split('|').nth(n - 1).unwrap_or("").to_string()
}

fn s(b: Vec<u8>) -> String {
    String::from_utf8(b).unwrap()
}

#[test]
fn es256_keys_signatures_and_verification() {
    let kp = g("tKp");
    assert_eq!(s(crypto::es256_keypair(g("tSeed").as_bytes())), kp);
    assert_eq!(s(crypto::es256_keypair(g("tSeed2").as_bytes())), g("tKp2"));
    let d = part(&kp, 1);
    assert_eq!(s(crypto::sign_es256(g("tMsg").as_bytes(), d.as_bytes())), g("tSigMsg"));
    let (a3, sig, x, y) = (g("tA3Input"), g("tA3Sig"), g("tA3X"), g("tA3Y"));
    assert_eq!(crypto::verify_es256(a3.as_bytes(), sig.as_bytes(), x.as_bytes(), y.as_bytes()), 1);
    let bad = format!("{}8", &a3[..a3.len() - 1]);
    assert_eq!(crypto::verify_es256(bad.as_bytes(), sig.as_bytes(), x.as_bytes(), y.as_bytes()), 0);
    assert_eq!(crypto::verify_es256(a3.as_bytes(), sig[..84].as_bytes(), x.as_bytes(), y.as_bytes()), 0);
    assert_eq!(crypto::verify_es256(a3.as_bytes(), sig.as_bytes(), y.as_bytes(), x.as_bytes()), -1);
    let (m, ms, w, ex, ey) = (g("tEsMsg"), g("tEsSig"), g("tEsWrong"), g("tEsX"), g("tEsY"));
    assert_eq!(crypto::verify_es256(m.as_bytes(), ms.as_bytes(), ex.as_bytes(), ey.as_bytes()), 1);
    assert_eq!(crypto::verify_es256(g("tEsBad").as_bytes(), ms.as_bytes(), ex.as_bytes(), ey.as_bytes()), 0);
    assert_eq!(crypto::verify_es256(m.as_bytes(), w.as_bytes(), ex.as_bytes(), ey.as_bytes()), 0);
    assert_eq!(crypto::verify_es256(b"a.b", b"!!!", ex.as_bytes(), ey.as_bytes()), -1);
    assert_eq!(crypto::verify_es256(b"a.b", b"AAAA", b"AAAA", b"AAAA"), -1);
    assert_eq!(crypto::sign_es256(b"x", b"_____wAAAAD__________7zm-q2nF56E87nKwvxjJVE"), b"");
    let (rm, rs, rn) = (g("tRsMsg"), g("tRsSig"), g("tRsN"));
    assert_eq!(crypto::verify_rs256(rm.as_bytes(), rs.as_bytes(), rn.as_bytes(), b"AQAB"), 1);
    assert_eq!(crypto::verify_rs256(g("tRsBad").as_bytes(), rs.as_bytes(), rn.as_bytes(), b"AQAB"), 0);
    assert_eq!(crypto::verify_rs256(rm.as_bytes(), rs[..340].as_bytes(), rn.as_bytes(), b"AQAB"), 0);
    assert_eq!(crypto::verify_rs256(rm.as_bytes(), rs.as_bytes(), rn.as_bytes(), b"AAAA"), -1);
}

#[test]
fn webauthn_virtual_authenticator() {
    let kp = g("tKp");
    let cred = g("tWaCred");
    assert_eq!(s(webauthn::make_credential(b"example.com", g("tSeed").as_bytes())), cred);
    assert_eq!(s(webauthn::parse_attestation(part(&cred, 1).as_bytes())), g("tWaParsed"));
    let asr = g("tWaAssertion");
    assert_eq!(s(webauthn::make_assertion(b"example.com", g("tWaCdata").as_bytes(), part(&kp, 1).as_bytes(), 7)), asr);
    let (auth, sig) = (part(&asr, 1), part(&asr, 2));
    assert_eq!(s(webauthn::parse_authdata(auth.as_bytes())), "5|7");
    let (x, y) = (part(&kp, 2), part(&kp, 3));
    let v = |cd: &str, sg: &str, kty: &[u8], x: &str, y: &str| {
        webauthn::verify(auth.as_bytes(), cd.as_bytes(), sg.as_bytes(), kty, x.as_bytes(), y.as_bytes())
    };
    assert_eq!(v(&g("tWaCdata"), &sig, b"EC", &x, &y), 1);
    assert_eq!(v(&g("tWaCdataOther"), &sig, b"EC", &x, &y), 0);
    assert_eq!(v(&g("tWaCdata"), &g("tWaSigDer"), b"EC", &x, &y), 1);
    assert_eq!(v(&g("tWaCdata"), &sig, b"EC", &part(&g("tKp2"), 2), &part(&g("tKp2"), 3)), 0);
    assert_eq!(v(&g("tWaCdata"), &sig, b"OKP", &x, &y), -1);
    let want = format!("cnNhLWNyZWRlbnRpYWwtMQ|RSA|{}|AQAB|3|65", g("tRsN"));
    assert_eq!(s(webauthn::parse_attestation(g("tWaRsaAtt").as_bytes())), want);
}

#[test]
fn saml_verifies_signs_and_reads_metadata() {
    let n = g("tSamlN");
    let claims = g("tSignedClaims");
    assert_eq!(s(xmldsig::saml_verify(g("tSignedAssertion").as_bytes(), b"RSA", n.as_bytes(), b"AQAB")), claims);
    assert_eq!(
        s(xmldsig::saml_verify(g("tTamperedAssertion").as_bytes(), b"RSA", n.as_bytes(), b"AQAB")),
        "0|the digest does not match -- the signed content was altered"
    );
    assert_eq!(s(xmldsig::saml_verify(g("tWrappedResponse").as_bytes(), b"RSA", n.as_bytes(), b"AQAB")), claims);
    let kp = g("tKp");
    let signed = s(xmldsig::saml_sign(g("tUnsigned").as_bytes(), part(&kp, 1).as_bytes()));
    assert_eq!(signed, g("tSignedEs256"));
    let (x, y) = (part(&kp, 2), part(&kp, 3));
    assert_eq!(s(xmldsig::saml_verify(signed.as_bytes(), b"EC", x.as_bytes(), y.as_bytes())), g("tLocalClaims"));
    let eve = signed.replace("bob@corp.com", "eve@corp.com");
    assert_eq!(
        s(xmldsig::saml_verify(eve.as_bytes(), b"EC", x.as_bytes(), y.as_bytes())),
        "0|the digest does not match -- the signed content was altered"
    );
    let meta = "<md:EntityDescriptor xmlns:md=\"urn:oasis:names:tc:SAML:2.0:metadata\" xmlns:ds=\"http://www.w3.org/2000/09/xmldsig#\" entityID=\"https://idp.example.org\"><md:IDPSSODescriptor><md:KeyDescriptor use=\"encryption\"><ds:X509Certificate>ENCRYPTIONCERT</ds:X509Certificate></md:KeyDescriptor><md:KeyDescriptor use=\"signing\"><ds:X509Certificate>\n  MIIB SIGN\n  CERT==\n</ds:X509Certificate></md:KeyDescriptor><md:SingleSignOnService Binding=\"urn:oasis:names:tc:SAML:2.0:bindings:HTTP-POST\" Location=\"https://idp.example.org/sso/post\"/><md:SingleSignOnService Binding=\"urn:oasis:names:tc:SAML:2.0:bindings:HTTP-Redirect\" Location=\"https://idp.example.org/sso/redirect\"/></md:IDPSSODescriptor></md:EntityDescriptor>";
    assert_eq!(s(xmldsig::saml_metadata(meta.as_bytes())), "https://idp.example.org|https://idp.example.org/sso/redirect|MIIBSIGNCERT==");
}

#[test]
fn certificates_are_read_by_mbedtls() {
    let x1 = g("tIsrgX1");
    assert_eq!(s(x509::certificate_key(x1.as_bytes())), g("tIsrgX1Key"));
    assert_eq!(s(x509::certificate_fingerprint(x1.as_bytes())), g("tIsrgX1Fp"));
    assert_eq!(s(x509::certificate_describe(x1.as_bytes())), g("tIsrgX1About"));
    let pem = format!("-----BEGIN CERTIFICATE-----\n{x1}\n-----END CERTIFICATE-----\n");
    assert_eq!(s(x509::certificate_fingerprint(pem.as_bytes())), g("tIsrgX1Fp"));
    let a = g("tAmazonCa3");
    assert_eq!(
        s(x509::certificate_key(a.as_bytes())),
        "EC|KZenxkF_wA2b6AEbVsbyUqW6LbIS6NIu1_rJxdiqbR8|c4E7O5hrOXwzpcVOho6AF2hiRVd9RFgdszflZwjrZt4"
    );
    assert_eq!(
        s(x509::certificate_describe(a.as_bytes())),
        "C=US, O=Amazon, CN=Amazon Root CA 3|2015-05-26T00:00:00Z|2040-05-26T00:00:00Z"
    );
    // P-384, read since stzlib d0b965b0c
    assert_eq!(s(x509::certificate_key(g("tIsrgX2").as_bytes())), g384("tX2Key"));
    assert_eq!(x509::certificate_key(b"AAAA"), b"");
}

#[test]
fn rsa_keys_sign_and_verify() {
    let rec = s(x509::rsa_keypair(2048));
    let (pem, n, e) = (part(&rec, 1), part(&rec, 2), part(&rec, 3));
    assert!(pem.starts_with("-----BEGIN"));
    assert_eq!(e, "AQAB");
    assert_eq!(s(x509::rsa_public_key(pem.as_bytes())), format!("{n}|{e}"));
    let sig = s(x509::rsa_sign(b"header.payload", pem.as_bytes()));
    assert_eq!(sig.len(), 342);
    assert_eq!(s(x509::rsa_sign(b"header.payload", pem.as_bytes())), sig);
    assert_eq!(crypto::verify_rs256(b"header.payload", sig.as_bytes(), n.as_bytes(), e.as_bytes()), 1);
    assert_eq!(crypto::verify_rs256(b"header.payloaD", sig.as_bytes(), n.as_bytes(), e.as_bytes()), 0);
    let signed = xmldsig::saml_sign_rsa(g("tUnsigned").as_bytes(), pem.as_bytes());
    assert_eq!(s(xmldsig::saml_verify(&signed, b"RSA", n.as_bytes(), e.as_bytes())), g("tLocalClaims"));
}

#[test]
fn es384_keys_signatures_and_verification() {
    let (kp, msg) = (g384("tKp"), g384("tMsg"));
    assert_eq!(s(crypto::es384_keypair(g384("tSeed").as_bytes())), kp);
    assert_eq!(s(crypto::es384_keypair(g384("tSeed2").as_bytes())), g384("tKp2"));
    let d = part(&kp, 1);
    assert_eq!(s(crypto::sign_es384(msg.as_bytes(), d.as_bytes())), g384("tSig"));
    assert_eq!(s(crypto::sign_es384(b"", d.as_bytes())), g384("tSigEmpty"));
    let v = |m: &str, sg: &str, x: &str, y: &str| crypto::verify_es384(m.as_bytes(), sg.as_bytes(), x.as_bytes(), y.as_bytes());
    let (rs, rx, ry) = (g384("tRfcSig"), g384("tRfcX"), g384("tRfcY"));
    assert_eq!(v("sample", &rs, &rx, &ry), 1);
    assert_eq!(v("Sample", &rs, &rx, &ry), 0);
    assert_eq!(v("sample", &rs, &ry, &rx), -1);
    let (om, os, ox, oy) = (g384("tOMsg"), g384("tOSig"), g384("tOX"), g384("tOY"));
    assert_eq!(v(&om, &os, &ox, &oy), 1);
    assert_eq!(v(&om, &os[..88], &ox, &oy), 0);
    assert_eq!(v(&om, &os, &ox[..43], &oy[..43]), -1);
    // an ES256 key signs nothing here, and a P-384 one nothing there
    assert_eq!(crypto::sign_es384(b"x", part(&g("tKp"), 1).as_bytes()), b"");
    assert_eq!(crypto::sign_es256(b"x", d.as_bytes()), b"");
    // n - 1 is the last key, n is none
    assert_eq!(crypto::sign_es384(b"x", g384("tN1").as_bytes()).len(), 128);
    assert_eq!(crypto::sign_es384(b"x", g384("tN").as_bytes()), b"");
}

#[test]
fn a_p384_key_signs_in_and_signs_assertions() {
    let (x, y) = (part(&g384("tKp"), 2), part(&g384("tKp"), 3));
    let v = |sg: &str| {
        webauthn::verify(g384("tAuth").as_bytes(), g384("tCd").as_bytes(), sg.as_bytes(), b"EC", x.as_bytes(), y.as_bytes())
    };
    assert_eq!(v(&g384("tRaw")), 1);
    assert_eq!(v(&g384("tDer")), 1);
    assert_eq!(v(&g384("tRaw")[..86]), -1);
    let signed = s(xmldsig::saml_sign(g("tUnsigned").as_bytes(), part(&g384("tKp"), 1).as_bytes()));
    assert_eq!(signed, g384("tS384"));
    for doc in [signed, g384("tMixed")] {
        assert_eq!(s(xmldsig::saml_verify(doc.as_bytes(), b"EC", x.as_bytes(), y.as_bytes())), g384("tClaims"));
    }
}

#[test]
fn passwords_codes_and_digests() {
    assert_eq!(s(crypto::pbkdf2(b"Password", b"NaCl", 80000, 64)).len(), 128);
    assert!(s(crypto::pbkdf2(b"passwd", b"salt", 1, 64)).starts_with("55ac046e56e3089f"));
    assert_eq!(s(crypto::hmac_sha256(&[11u8; 20], b"Hi There")), "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7");
    assert_eq!(crypto::argon2id_verify(g("tArgonD").as_bytes(), b"password"), 1);
    assert_eq!(crypto::argon2id_verify(b"$argon2x$v=19$m=256,t=2,p=1$c29tZXNhbHQ$nf65EOgLrQMR/uIPnA4rEsF5h7TKyQwu9U1bMCHGi/4", b"password"), 0);
    assert_eq!(crypto::argon2id_verify(b"$argon2id$v=19$m=256,t=2,p=1$c29tZXNhbHQ", b"password"), -1);
    assert_eq!(crypto::argon2id_verify(b"$argon2id$v=19$m=256,t=2,p=1$c2FsdA$nf65EOgLrQMR/uIPnA4rEsF5h7TKyQwu9U1bMCHGi/4", b"password"), -1);
    let h = s(crypto::argon2id_hash(b"correct horse"));
    assert!(h.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"));
    assert_eq!(h.len(), 118);
    assert_eq!(crypto::argon2id_verify(h.as_bytes(), b"correct horse"), 1);
    assert_eq!(s(crypto::totp(b"3132333435363738393031323334353637383930", 37037036, 8, 1)), "07081804");
    assert_eq!(s(crypto::totp(b"3132333435363738393031323334353637383930313233343536373839303132", 666666666, 8, 2)), "77737706");
    assert_eq!(crypto::fnv64(b""), 14695981039346656037u64 as f64);
}

#[test]
fn xml_pretty_and_paths() {
    let sample = g("tSample");
    let want = "<library xmlns=\"urn:lib\" name=\"City\">\n  <book isbn=\"1\">\n    <title>Dune</title>\n    <year>1965</year>\n  </book>\n  <book isbn=\"2\">\n    <title>Ubik</title>\n    <year>1969</year>\n  </book>\n</library>\n";
    assert_eq!(s(xml::pretty(sample.as_bytes())), want);
    assert_eq!(s(xml::children(sample.as_bytes(), b"")), "book\nbook");
    assert_eq!(xml::text(b"<r>caf&#233;</r>", b"r"), "caf\u{e9}".as_bytes());
    let ns = b"<a:Root xmlns:a=\"urn:A\" xmlns=\"urn:D\" id=\"1\"><a:Kid k=\"v\">hello</a:Kid><Plain/></a:Root>";
    assert_eq!(xml::namespace(ns, b"Root/Plain"), b"urn:D");
    assert_eq!(xml::count(b"<broken>", b"x"), -1);
}
