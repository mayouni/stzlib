//! XML Signature and SAML on the shared XML parser: engine/src/xmldsig.zig, ported function by function, with the
//! RSA signing of the bridge's `ring_SamlSignRsa` (x509.zig's rsa_sign as the signer).
//!
//! The wrapping defence is the Zig's: exactly one Signature and one Reference, a same-document "#id" reference to one
//! element that envelopes the signature, and the claims read only from a second parse of the bytes the signature
//! covers. Where it is not the Zig: no fixed buffer -- an assertion whose canonical form passes 32 KiB is verified,
//! where Zig could not canonicalise it; a record, a signed assertion or an ID of any length is answered whole.

use crate::codec;
use crate::crypto;
use crate::x509;
use crate::xml::{Doc, canonicalize, is_space};

const DS: &[u8] = b"http://www.w3.org/2000/09/xmldsig#";
const SAMLNS: &[u8] = b"urn:oasis:names:tc:SAML:2.0:assertion";
const MD: &[u8] = b"urn:oasis:names:tc:SAML:2.0:metadata";
const EXC: &[u8] = b"http://www.w3.org/2001/10/xml-exc-c14n#";

struct SigResult {
    ok: bool,
    signed_start: usize,
    signed_end: usize,
    why: &'static str,
}

fn refused(why: &'static str) -> SigResult {
    SigResult { ok: false, signed_start: 0, signed_end: 0, why }
}

/// Standard base64 with the whitespace XML wraps it in removed (xmldsig.zig's b64StdDecode): at most 2,048
/// characters and `cap` decoded bytes, as the Zig's buffers took.
fn b64_std_decode(src: &[u8], cap: usize) -> Option<Vec<u8>> {
    let clean: Vec<u8> = src.iter().copied().filter(|c| !is_space(*c)).collect();
    if clean.len() > 2048 {
        return None;
    }
    if clean.len() % 4 == 0 {
        let mut size = clean.len() / 4 * 3;
        if clean.last() == Some(&b'=') {
            size -= 1;
        }
        if clean.len() >= 2 && clean[clean.len() - 2] == b'=' {
            size -= 1;
        }
        if size > cap {
            return None;
        }
    }
    codec::std_decode(&clean)
}

fn inclusive_prefixes<'a>(doc: &Doc<'a>) -> &'a [u8] {
    if let Some(n) = doc.find(EXC, b"InclusiveNamespaces") {
        if let Some(v) = doc.attr_value(n, b"", b"PrefixList") {
            return v;
        }
    }
    &DS[..0]
}

/// Verifies an ENVELOPED signature in `doc`. kty "EC": (k1, k2) = (x, y); "RSA": (n, e); base64url.
fn verify_signature(doc: &Doc, kty: &[u8], k1: &[u8], k2: &[u8]) -> SigResult {
    if doc.count_of(DS, b"Signature") != 1 {
        return refused("expected exactly one Signature");
    }
    if doc.count_of(DS, b"Reference") != 1 {
        return refused("expected exactly one Reference");
    }
    let Some(sig) = doc.find(DS, b"Signature") else { return refused("no Signature") };
    let Some(si) = doc.find(DS, b"SignedInfo") else { return refused("no SignedInfo") };
    let Some(reference) = doc.find(DS, b"Reference") else { return refused("no Reference") };
    let Some(dv) = doc.find(DS, b"DigestValue") else { return refused("no DigestValue") };
    let Some(sv) = doc.find(DS, b"SignatureValue") else { return refused("no SignatureValue") };

    let Some(uri) = doc.attr_value(reference, b"", b"URI") else { return refused("Reference has no URI") };
    if uri.len() < 2 || uri[0] != b'#' {
        return refused("only same-document #id references are accepted");
    }
    let want_id = &uri[1..];

    let mut target: Option<usize> = None;
    for i in 0..doc.nodes.len() {
        if doc.attr_value(i, b"", b"ID") == Some(want_id) {
            if target.is_some() {
                return refused("duplicate ID in document");
            }
            target = Some(i);
        }
    }
    let Some(tgt) = target else { return refused("the Reference points at no element") };
    let (s, t) = (&doc.nodes[sig], &doc.nodes[tgt]);
    if !(s.start > t.start && s.end <= t.end) {
        return refused("the signature is not enveloped in the element it references");
    }

    // each element of the document walks this list, before any signature is checked
    let inclusive = inclusive_prefixes(doc);
    if inclusive.len() > 4096 {
        return refused("the list of prefixes is too long");
    }

    // 1. the DIGEST, over the referenced element minus the Signature
    let c14n = canonicalize(doc, tgt, Some(sig), inclusive);
    let Some(wd) = b64_std_decode(doc.text_of(dv), 64) else { return refused("DigestValue is not valid base64") };
    // SHA-256 or SHA-384, by the digest's own length; any other length is refused
    let same = if wd.len() == 48 { wd == crate::mbed::sha384(&c14n) } else { wd == crate::mbed::sha256(&c14n) };
    if !same {
        return refused("the digest does not match -- the signed content was altered");
    }

    // 2. the SIGNATURE, over the canonical SignedInfo
    let signed_info = canonicalize(doc, si, None, inclusive);
    let Some(rs) = b64_std_decode(doc.text_of(sv), 512) else { return refused("SignatureValue is not valid base64") };
    let sb = codec::url_encode(&rs);
    let v = if kty == b"EC" {
        crypto::verify_jws(crypto::curve_of_key(k1), &signed_info, sb.as_bytes(), k1, k2)
    } else if kty == b"RSA" {
        crypto::verify_rs256(&signed_info, sb.as_bytes(), k1, k2)
    } else {
        return refused("unsupported key type");
    };
    if v != 1 {
        return refused("the signature does not verify against the key");
    }
    SigResult { ok: true, signed_start: t.start, signed_end: t.end, why: "" }
}

/// A claim: the separator and line ends are replaced, so a crafted claim never forges a field.
fn put_field(out: &mut Vec<u8>, v: &[u8]) {
    out.extend(v.iter().map(|c| if *c == b'|' || *c == b'\n' || *c == b'\r' { b'_' } else { *c }));
}

fn child_text<'a>(doc: &Doc<'a>, uri: &[u8], local: &[u8]) -> &'a [u8] {
    match doc.find(uri, local) {
        Some(n) => doc.text_of(n),
        None => &SAMLNS[..0],
    }
}

/// Verifies a SAML Response or Assertion and reads its claims from the signed bytes only:
/// "ok|why|issuer|nameID|audience|notBefore|notOnOrAfter|sessionIndex", ok being 1 or 0.
pub fn saml_verify(xml: &[u8], kty: &[u8], k1: &[u8], k2: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let Ok(doc) = Doc::parse(xml) else {
        out.extend_from_slice(b"0|the document is not well-formed XML (or declares a DOCTYPE/ENTITY, which is refused)");
        return out;
    };
    let r = verify_signature(&doc, kty, k1, k2);
    if !r.ok {
        out.extend_from_slice(b"0|");
        out.extend_from_slice(r.why.as_bytes());
        return out;
    }
    // re-parse ONLY what the signature covered
    let Ok(sdoc) = Doc::parse(&xml[r.signed_start..r.signed_end]) else {
        out.extend_from_slice(b"0|the signed region does not parse on its own");
        return out;
    };
    if sdoc.nodes[0].local != b"Assertion" {
        out.extend_from_slice(b"0|the signature does not cover an Assertion");
        return out;
    }
    if sdoc.count_of(SAMLNS, b"Assertion") != 1 {
        out.extend_from_slice(b"0|the signed region holds more than one Assertion");
        return out;
    }
    let mut cond_nb: &[u8] = b"";
    let mut cond_na: &[u8] = b"";
    if let Some(c) = sdoc.find(SAMLNS, b"Conditions") {
        cond_nb = sdoc.attr_value(c, b"", b"NotBefore").unwrap_or(b"");
        cond_na = sdoc.attr_value(c, b"", b"NotOnOrAfter").unwrap_or(b"");
    }
    let mut session: &[u8] = b"";
    if let Some(a) = sdoc.find(SAMLNS, b"AuthnStatement") {
        session = sdoc.attr_value(a, b"", b"SessionIndex").unwrap_or(b"");
    }
    out.extend_from_slice(b"1||");
    put_field(&mut out, child_text(&sdoc, SAMLNS, b"Issuer"));
    out.push(b'|');
    put_field(&mut out, child_text(&sdoc, SAMLNS, b"NameID"));
    out.push(b'|');
    put_field(&mut out, child_text(&sdoc, SAMLNS, b"Audience"));
    out.push(b'|');
    put_field(&mut out, cond_nb);
    out.push(b'|');
    put_field(&mut out, cond_na);
    out.push(b'|');
    put_field(&mut out, session);
    out
}

/// Signs an unsigned assertion: the digest of its canonical form, the SignedInfo committing to it, the signature of
/// the canonical SignedInfo by `signer` (which answers base64url, "" on failure), spliced in after Issuer. "" when
/// the document is not an Assertion with an ID and an Issuer, or the signer refuses.
fn sign_with(xml: &[u8], alg: &[u8], sha384: bool, signer: impl FnOnce(&[u8]) -> Vec<u8>) -> Vec<u8> {
    let Ok(doc) = Doc::parse(xml) else { return Vec::new() };
    if doc.nodes[0].local != b"Assertion" {
        return Vec::new();
    }
    let Some(id) = doc.attr_value(0, b"", b"ID") else { return Vec::new() };

    // 1. the digest of the assertion as it stands
    let c14n = canonicalize(&doc, 0, None, b"");
    let (digest_b64, digest_alg) = if sha384 {
        (codec::std_encode(&crate::mbed::sha384(&c14n)), &b"http://www.w3.org/2001/04/xmldsig-more#sha384"[..])
    } else {
        (codec::std_encode(&crate::mbed::sha256(&c14n)), &b"http://www.w3.org/2001/04/xmlenc#sha256"[..])
    };

    // 2. the SignedInfo that commits to it
    let mut si: Vec<u8> = Vec::new();
    for part in [
        &b"<ds:SignedInfo xmlns:ds=\""[..],
        DS,
        b"\"><ds:CanonicalizationMethod Algorithm=\"http://www.w3.org/2001/10/xml-exc-c14n#\"/><ds:SignatureMethod Algorithm=\"",
        alg,
        b"\"/><ds:Reference URI=\"#",
        id,
        b"\"><ds:Transforms><ds:Transform Algorithm=\"http://www.w3.org/2000/09/xmldsig#enveloped-signature\"/><ds:Transform Algorithm=\"http://www.w3.org/2001/10/xml-exc-c14n#\"/></ds:Transforms><ds:DigestMethod Algorithm=\"",
        digest_alg,
        b"\"/><ds:DigestValue>",
        digest_b64.as_bytes(),
        b"</ds:DigestValue></ds:Reference></ds:SignedInfo>",
    ] {
        si.extend_from_slice(part);
    }

    // 3. the signature of the CANONICAL SignedInfo
    let Ok(si_doc) = Doc::parse(&si) else { return Vec::new() };
    let si_c14n = canonicalize(&si_doc, 0, None, b"");
    let sig_b64u = signer(&si_c14n);
    if sig_b64u.is_empty() {
        return Vec::new();
    }
    let Some(raw) = codec::url_decode(&sig_b64u) else { return Vec::new() };
    let sig_std = codec::std_encode(&raw);

    // 4. spliced in right after </...Issuer>
    let Some(issuer) = doc.find(SAMLNS, b"Issuer") else { return Vec::new() };
    let at = doc.nodes[issuer].end;
    let mut out = Vec::new();
    out.extend_from_slice(&xml[..at]);
    for part in [
        &b"<ds:Signature xmlns:ds=\""[..],
        DS,
        b"\">",
        &si,
        b"<ds:SignatureValue>",
        sig_std.as_bytes(),
        b"</ds:SignatureValue></ds:Signature>",
    ] {
        out.extend_from_slice(part);
    }
    out.extend_from_slice(&xml[at..]);
    out
}

/// Signs an unsigned assertion with an ES256 or ES384 private key (base64url d, 43 characters or 64: the length decides
/// the curve, the signature method and the digest).
pub fn saml_sign(xml: &[u8], d: &[u8]) -> Vec<u8> {
    let c = crypto::curve_of_key(d);
    let p384 = c.size == 48;
    let alg: &[u8] = if p384 {
        b"http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha384"
    } else {
        b"http://www.w3.org/2001/04/xmldsig-more#ecdsa-sha256"
    };
    sign_with(xml, alg, p384, |m| crypto::sign_jws(c, m, d))
}

/// Signs an unsigned assertion RSA-SHA256 with a PEM private key.
pub fn saml_sign_rsa(xml: &[u8], pem: &[u8]) -> Vec<u8> {
    sign_with(xml, b"http://www.w3.org/2001/04/xmldsig-more#rsa-sha256", false, |m| x509::rsa_sign(m, pem))
}

/// An IdP's metadata -> "entityID|ssoUrl|certificateBase64" ("" when it names no entity or no certificate).
pub fn saml_metadata(xml: &[u8]) -> Vec<u8> {
    let Ok(doc) = Doc::parse(xml) else { return Vec::new() };
    let mut entity: &[u8] = b"";
    if let Some(v) = doc.attr_value(0, b"", b"entityID") {
        entity = v;
    } else if let Some(ed) = doc.find(MD, b"EntityDescriptor") {
        entity = doc.attr_value(ed, b"", b"entityID").unwrap_or(b"");
    }

    // the redirect-binding SSO endpoint, else whichever comes first
    let mut sso: &[u8] = b"";
    for i in 0..doc.nodes.len() {
        if doc.nodes[i].local != b"SingleSignOnService" {
            continue;
        }
        let Some(loc) = doc.attr_value(i, b"", b"Location") else { continue };
        let binding = doc.attr_value(i, b"", b"Binding").unwrap_or(b"");
        if sso.is_empty() {
            sso = loc;
        }
        if crate::xml::contains(binding, b"HTTP-Redirect") {
            sso = loc;
            break;
        }
    }

    // the signing certificate: the first one, then any whose KeyDescriptor says use="signing" (or nothing)
    let mut cert: &[u8] = b"";
    for i in 0..doc.nodes.len() {
        if doc.nodes[i].local != b"X509Certificate" {
            continue;
        }
        let text = doc.text_of(i);
        if text.is_empty() {
            continue;
        }
        if cert.is_empty() {
            cert = text;
        }
        let mut p = doc.nodes[i].parent;
        while let Some(pi) = p {
            if doc.nodes[pi].local == b"KeyDescriptor" {
                let used = doc.attr_value(pi, b"", b"use").unwrap_or(b"");
                if used.is_empty() || used == b"signing" {
                    cert = text;
                }
                break;
            }
            p = doc.nodes[pi].parent;
        }
    }
    if entity.is_empty() || cert.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    out.extend_from_slice(entity);
    out.push(b'|');
    out.extend_from_slice(sso);
    out.push(b'|');
    out.extend(cert.iter().copied().filter(|c| !is_space(*c)));
    out
}
