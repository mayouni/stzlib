const std = @import("std");
const crypto = @import("crypto.zig");
const webauthn = @import("webauthn.zig");
const xmldsig = @import("xmldsig.zig");
const xmlmod = @import("xml.zig");
const x509 = @import("x509.zig");
const R = @import("ring_api.zig");
const cell = @import("secret_cell.zig");

const gn = R.ring_vm_api_getnumber;
const gs = R.ring_vm_api_getstring;
const gss = R.ring_vm_api_getstringsize;
const rn = R.ring_vm_api_retnumber;
const rs2 = R.ring_vm_api_retstring2;

fn ring_Sha256(p: *anyopaque) callconv(.c) void {
    const ptr: [*]const u8 = @ptrCast(gs(p, 1));
    const len: usize = @intCast(gss(p, 1));
    var buf: [64]u8 = undefined;
    const n = crypto.crypto_sha256(ptr, len, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineCryptoHmacSha256(cKey, cMessage) -> 64-hex mac
fn ring_HmacSha256(p: *anyopaque) callconv(.c) void {
    const kptr: [*]const u8 = @ptrCast(gs(p, 1));
    const klen: usize = @intCast(gss(p, 1));
    const mptr: [*]const u8 = @ptrCast(gs(p, 2));
    const mlen: usize = @intCast(gss(p, 2));
    var buf: [64]u8 = undefined;
    const n = crypto.crypto_hmac_sha256(kptr, klen, mptr, mlen, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

fn ring_Md5(p: *anyopaque) callconv(.c) void {
    const ptr: [*]const u8 = @ptrCast(gs(p, 1));
    const len: usize = @intCast(gss(p, 1));
    var buf: [32]u8 = undefined;
    const n = crypto.crypto_md5(ptr, len, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

fn ring_Crc32(p: *anyopaque) callconv(.c) void {
    const ptr: [*]const u8 = @ptrCast(gs(p, 1));
    const len: usize = @intCast(gss(p, 1));
    rn(p, @floatFromInt(crypto.crypto_crc32(ptr, len)));
}

fn ring_Fnv32(p: *anyopaque) callconv(.c) void {
    const ptr: [*]const u8 = @ptrCast(gs(p, 1));
    const len: usize = @intCast(gss(p, 1));
    rn(p, @floatFromInt(crypto.crypto_fnv32(ptr, len)));
}

fn ring_Fnv64(p: *anyopaque) callconv(.c) void {
    const ptr: [*]const u8 = @ptrCast(gs(p, 1));
    const len: usize = @intCast(gss(p, 1));
    rn(p, @floatFromInt(crypto.crypto_fnv64(ptr, len)));
}

fn ring_ConstEqual(p: *anyopaque) callconv(.c) void {
    const a: [*]const u8 = @ptrCast(gs(p, 1));
    const al: usize = @intCast(gss(p, 1));
    const b: [*]const u8 = @ptrCast(gs(p, 2));
    const bl: usize = @intCast(gss(p, 2));
    if (al != bl) {
        rn(p, 0);
        return;
    }
    rn(p, @floatFromInt(crypto.crypto_equal(a, b, al)));
}

// StzEngineCryptoPbkdf2(cPassword, cSalt, nRounds, nDkLen) -> hex derived key.
fn ring_Pbkdf2(p: *anyopaque) callconv(.c) void {
    const pw: [*]const u8 = @ptrCast(gs(p, 1));
    const pl: usize = @intCast(gss(p, 1));
    const s: [*]const u8 = @ptrCast(gs(p, 2));
    const sl: usize = @intCast(gss(p, 2));
    const rounds: u32 = @intFromFloat(gn(p, 3));
    const dk_len: usize = @intFromFloat(gn(p, 4));
    var buf: [128]u8 = undefined;
    const n = crypto.crypto_pbkdf2_sha256(pw, pl, s, sl, rounds, dk_len, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// ── R3: Argon2id + XChaCha20-Poly1305 ──

// StzEngineCryptoArgon2idHash(cPassword) -> "$argon2id$v=19$..." ("" on failure)
fn ring_Argon2idHash(p: *anyopaque) callconv(.c) void {
    var buf: [160]u8 = undefined;
    const n = crypto.crypto_argon2id_hash(@ptrCast(gs(p, 1)), @intCast(gss(p, 1)), &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineCryptoArgon2idVerify(cPhc, cPassword) -> 1 match, 0 no, -1 not an Argon2 hash
fn ring_Argon2idVerify(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(crypto.crypto_argon2id_verify(@ptrCast(gs(p, 1)), @intCast(gss(p, 1)), @ptrCast(gs(p, 2)), @intCast(gss(p, 2)))));
}

// StzEngineCryptoSeal(cKeyHex64, cPlain, cAad) -> hex blob; raises on a bad key
fn ring_AeadSeal(p: *anyopaque) callconv(.c) void {
    const pt_len: usize = @intCast(gss(p, 2));
    const cap = (pt_len + crypto.AEAD_OVERHEAD) * 2;
    const out = std.heap.c_allocator.alloc(u8, cap) catch return R.ring_vm_error(p, "seal: out of memory");
    defer std.heap.c_allocator.free(out);
    const n = crypto.crypto_aead_seal(@ptrCast(gs(p, 1)), @intCast(gss(p, 1)), @ptrCast(gs(p, 2)), pt_len, @ptrCast(gs(p, 3)), @intCast(gss(p, 3)), out.ptr, cap);
    if (n == -2) return R.ring_vm_error(p, "seal: the key must be 64 hex characters (32 bytes) -- see StzNewSealKey()");
    if (n < 0) return R.ring_vm_error(p, "seal: failed");
    rs2(p, out.ptr, @intCast(n));
}

// StzEngineCryptoOpen(cKeyHex64, cBlobHex, cAad) -> plaintext; RAISES when
// the key, the data or the aad do not match -- never returns garbage
fn ring_AeadOpen(p: *anyopaque) callconv(.c) void {
    const blob_len: usize = @intCast(gss(p, 2));
    const cap = blob_len / 2 + 1;
    const out = std.heap.c_allocator.alloc(u8, cap) catch return R.ring_vm_error(p, "open: out of memory");
    defer std.heap.c_allocator.free(out);
    const n = crypto.crypto_aead_open(@ptrCast(gs(p, 1)), @intCast(gss(p, 1)), @ptrCast(gs(p, 2)), blob_len, @ptrCast(gs(p, 3)), @intCast(gss(p, 3)), out.ptr, cap);
    if (n == -1) return R.ring_vm_error(p, "open: refused -- wrong key, or the sealed data was altered");
    if (n == -2) return R.ring_vm_error(p, "open: the key must be 64 hex characters (32 bytes)");
    if (n < 0) return R.ring_vm_error(p, "open: not a sealed blob");
    rs2(p, out.ptr, @intCast(n));
    std.crypto.secureZero(u8, out[0..@intCast(n)]);
}

// StzEngineCryptoHexEncode(cBytes) -> lowercase hex; any bytes, tabs and
// newlines included, become plain ASCII
fn ring_HexEncode(p: *anyopaque) callconv(.c) void {
    const n: usize = @intCast(gss(p, 1));
    const src: [*]const u8 = @ptrCast(gs(p, 1));
    const out = std.heap.c_allocator.alloc(u8, n * 2 + 1) catch return R.ring_vm_error(p, "hex: out of memory");
    defer std.heap.c_allocator.free(out);
    const hex = "0123456789abcdef";
    for (src[0..n], 0..) |b, i| {
        out[i * 2] = hex[b >> 4];
        out[i * 2 + 1] = hex[b & 0x0f];
    }
    rs2(p, out.ptr, @intCast(n * 2));
}

// StzEngineCryptoHexDecode(cHex) -> the bytes; raises on malformed hex
fn ring_HexDecode(p: *anyopaque) callconv(.c) void {
    const n: usize = @intCast(gss(p, 1));
    if (n % 2 != 0) return R.ring_vm_error(p, "hex: odd length");
    const src: [*]const u8 = @ptrCast(gs(p, 1));
    const out = std.heap.c_allocator.alloc(u8, n / 2 + 1) catch return R.ring_vm_error(p, "hex: out of memory");
    defer std.heap.c_allocator.free(out);
    const got = std.fmt.hexToBytes(out[0 .. n / 2], src[0..n]) catch return R.ring_vm_error(p, "hex: not hexadecimal");
    rs2(p, got.ptr, @intCast(got.len));
}

// StzEngineCryptoRandomHex(nBytes) -> hex string of nBytes CSPRNG bytes.
fn ring_RandomHex(p: *anyopaque) callconv(.c) void {
    const nbytes: usize = @intFromFloat(gn(p, 1));
    var buf: [128]u8 = undefined;
    const n = crypto.crypto_random_hex(nbytes, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineCryptoTotp(cKeyHex, nCounter, nDigits, nAlgo) -> the decimal code.
// Key is hex (base32 decode happens Ring-side); algo 1 = SHA1, 2 = SHA256.
fn ring_Totp(p: *anyopaque) callconv(.c) void {
    const k: [*]const u8 = @ptrCast(gs(p, 1));
    const kl: usize = @intCast(gss(p, 1));
    const counter: u64 = @intFromFloat(gn(p, 2));
    const digits: u32 = @intFromFloat(gn(p, 3));
    const algo: u32 = @intFromFloat(gn(p, 4));
    var buf: [16]u8 = undefined;
    const n = crypto.crypto_totp(k, kl, counter, digits, algo, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineCryptoVerifyEs256(cSigningInput, cSigB64Url, cXB64Url, cYB64Url) -> 1/0/-1
// ES256 = ECDSA P-256 + SHA-256; x/y are the JWK coordinates.
fn ring_VerifyEs256(p: *anyopaque) callconv(.c) void {
    const m: [*]const u8 = @ptrCast(gs(p, 1));
    const ml: usize = @intCast(gss(p, 1));
    const s: [*]const u8 = @ptrCast(gs(p, 2));
    const sl: usize = @intCast(gss(p, 2));
    const x: [*]const u8 = @ptrCast(gs(p, 3));
    const xl: usize = @intCast(gss(p, 3));
    const y: [*]const u8 = @ptrCast(gs(p, 4));
    const yl: usize = @intCast(gss(p, 4));
    rn(p, @floatFromInt(crypto.crypto_verify_es256(m, ml, s, sl, x, xl, y, yl)));
}

// StzEngineCryptoVerifyRs256(cSigningInput, cSigB64Url, cNB64Url, cEB64Url) -> 1/0/-1
// RS256 = RSASSA-PKCS1-v1_5 + SHA-256; n/e are the JWK modulus and exponent.
fn ring_VerifyRs256(p: *anyopaque) callconv(.c) void {
    const m: [*]const u8 = @ptrCast(gs(p, 1));
    const ml: usize = @intCast(gss(p, 1));
    const s: [*]const u8 = @ptrCast(gs(p, 2));
    const sl: usize = @intCast(gss(p, 2));
    const n: [*]const u8 = @ptrCast(gs(p, 3));
    const nl: usize = @intCast(gss(p, 3));
    const e: [*]const u8 = @ptrCast(gs(p, 4));
    const el: usize = @intCast(gss(p, 4));
    rn(p, @floatFromInt(crypto.crypto_verify_rs256(m, ml, s, sl, n, nl, e, el)));
}

// StzEngineCryptoB64UrlDecode(cB64Url) -> the decoded text (a JWT header/payload).
fn ring_B64UrlDecode(p: *anyopaque) callconv(.c) void {
    const s: [*]const u8 = @ptrCast(gs(p, 1));
    const sl: usize = @intCast(gss(p, 1));
    var buf: [8192]u8 = undefined;
    const n = crypto.crypto_b64url_decode(s, sl, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineCryptoEs256KeyPair(cSeedHexOrEmpty) -> "d|x|y" (base64url).
fn ring_Es256KeyPair(p: *anyopaque) callconv(.c) void {
    const s: [*]const u8 = @ptrCast(gs(p, 1));
    const sl: usize = @intCast(gss(p, 1));
    var buf: [256]u8 = undefined;
    const n = crypto.crypto_es256_keypair(s, sl, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineCryptoSignEs256(cSigningInput, cPrivDB64) -> the base64url signature.
fn ring_SignEs256(p: *anyopaque) callconv(.c) void {
    const m: [*]const u8 = @ptrCast(gs(p, 1));
    const ml: usize = @intCast(gss(p, 1));
    const d: [*]const u8 = @ptrCast(gs(p, 2));
    const dl: usize = @intCast(gss(p, 2));
    var buf: [128]u8 = undefined;
    const n = crypto.crypto_sign_es256(m, ml, d, dl, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// ES384 = ECDSA P-384 + SHA-384, the same three calls: StzEngineCryptoVerifyEs384 -> 1/0/-1,
// StzEngineCryptoEs384KeyPair(cSeedHex96OrEmpty) -> "d|x|y", StzEngineCryptoSignEs384 -> the signature.
fn ring_VerifyEs384(p: *anyopaque) callconv(.c) void {
    const m: [*]const u8 = @ptrCast(gs(p, 1));
    const ml: usize = @intCast(gss(p, 1));
    const s: [*]const u8 = @ptrCast(gs(p, 2));
    const sl: usize = @intCast(gss(p, 2));
    const x: [*]const u8 = @ptrCast(gs(p, 3));
    const xl: usize = @intCast(gss(p, 3));
    const y: [*]const u8 = @ptrCast(gs(p, 4));
    const yl: usize = @intCast(gss(p, 4));
    rn(p, @floatFromInt(crypto.crypto_verify_es384(m, ml, s, sl, x, xl, y, yl)));
}

fn ring_Es384KeyPair(p: *anyopaque) callconv(.c) void {
    const s: [*]const u8 = @ptrCast(gs(p, 1));
    const sl: usize = @intCast(gss(p, 1));
    var buf: [256]u8 = undefined;
    const n = crypto.crypto_es384_keypair(s, sl, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

fn ring_SignEs384(p: *anyopaque) callconv(.c) void {
    const m: [*]const u8 = @ptrCast(gs(p, 1));
    const ml: usize = @intCast(gss(p, 1));
    const d: [*]const u8 = @ptrCast(gs(p, 2));
    const dl: usize = @intCast(gss(p, 2));
    var buf: [128]u8 = undefined;
    const n = crypto.crypto_sign_es384(m, ml, d, dl, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// ── WebAuthn / passkeys ──────────────────────────────────────

// StzEngineWebAuthnParseAttestation(cAttObjB64) -> "credId|kty|k1|k2|count|flags"
fn ring_WaParseAtt(p: *anyopaque) callconv(.c) void {
    const a: [*]const u8 = @ptrCast(gs(p, 1));
    const al: usize = @intCast(gss(p, 1));
    var buf: [4096]u8 = undefined;
    const n = webauthn.webauthn_parse_attestation(a, al, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineWebAuthnVerify(cAuthDataB64, cClientDataB64, cSigB64, cKty, cK1, cK2) -> 1/0/-1
fn ring_WaVerify(p: *anyopaque) callconv(.c) void {
    const a: [*]const u8 = @ptrCast(gs(p, 1));
    const al: usize = @intCast(gss(p, 1));
    const c: [*]const u8 = @ptrCast(gs(p, 2));
    const cl: usize = @intCast(gss(p, 2));
    const s: [*]const u8 = @ptrCast(gs(p, 3));
    const sl: usize = @intCast(gss(p, 3));
    const kt: [*]const u8 = @ptrCast(gs(p, 4));
    const ktl: usize = @intCast(gss(p, 4));
    const k1: [*]const u8 = @ptrCast(gs(p, 5));
    const k1l: usize = @intCast(gss(p, 5));
    const k2: [*]const u8 = @ptrCast(gs(p, 6));
    const k2l: usize = @intCast(gss(p, 6));
    rn(p, @floatFromInt(webauthn.webauthn_verify(a, al, c, cl, s, sl, kt, ktl, k1, k1l, k2, k2l)));
}

// StzEngineWebAuthnParseAuthData(cAuthDataB64) -> "flags|signCount"
fn ring_WaParseAuthData(p: *anyopaque) callconv(.c) void {
    const a: [*]const u8 = @ptrCast(gs(p, 1));
    const al: usize = @intCast(gss(p, 1));
    var buf: [64]u8 = undefined;
    const n = webauthn.webauthn_parse_authdata(a, al, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineWebAuthnMakeCredential(cRpId, cSeedHexOrEmpty) -> "attObj|priv|credId"
fn ring_WaMakeCred(p: *anyopaque) callconv(.c) void {
    const r: [*]const u8 = @ptrCast(gs(p, 1));
    const rl: usize = @intCast(gss(p, 1));
    const s: [*]const u8 = @ptrCast(gs(p, 2));
    const sl: usize = @intCast(gss(p, 2));
    var buf: [4096]u8 = undefined;
    const n = webauthn.webauthn_make_credential(r, rl, s, sl, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineWebAuthnMakeAssertion(cRpId, cClientDataB64, cPrivB64, nCount) -> "authData|sig"
fn ring_WaMakeAssertion(p: *anyopaque) callconv(.c) void {
    const r: [*]const u8 = @ptrCast(gs(p, 1));
    const rl: usize = @intCast(gss(p, 1));
    const c: [*]const u8 = @ptrCast(gs(p, 2));
    const cl: usize = @intCast(gss(p, 2));
    const d: [*]const u8 = @ptrCast(gs(p, 3));
    const dl: usize = @intCast(gss(p, 3));
    const cnt: u32 = @intFromFloat(gn(p, 4));
    var buf: [1024]u8 = undefined;
    const n = webauthn.webauthn_make_assertion(r, rl, c, cl, d, dl, cnt, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineSamlVerify(cXml, cKty, cK1, cK2) -> "ok|why|issuer|nameID|audience|notBefore|notOnOrAfter|sessionIndex"
fn ring_SamlVerify(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const xl: usize = @intCast(gss(p, 1));
    const kt: [*]const u8 = @ptrCast(gs(p, 2));
    const ktl: usize = @intCast(gss(p, 2));
    const k1: [*]const u8 = @ptrCast(gs(p, 3));
    const k1l: usize = @intCast(gss(p, 3));
    const k2: [*]const u8 = @ptrCast(gs(p, 4));
    const k2l: usize = @intCast(gss(p, 4));
    var buf: [8192]u8 = undefined;
    const n = xmldsig.saml_verify(x, xl, kt, ktl, k1, k1l, k2, k2l, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineSamlSign(cUnsignedAssertionXml, cPrivDB64) -> the signed assertion XML
fn ring_SamlSign(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const xl: usize = @intCast(gss(p, 1));
    const d: [*]const u8 = @ptrCast(gs(p, 2));
    const dl: usize = @intCast(gss(p, 2));
    var buf: [65536]u8 = undefined;
    const n = xmldsig.saml_sign(x, xl, d, dl, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// ── X.509 certificates ───────────────────────────────────────

// StzEngineCertificateKey(cPemOrBareB64) -> "RSA|n|e" or "EC|x|y" (base64url)
fn ring_CertKey(p: *anyopaque) callconv(.c) void {
    const s: [*]const u8 = @ptrCast(gs(p, 1));
    const sl: usize = @intCast(gss(p, 1));
    var buf: [4096]u8 = undefined;
    const n = x509.x509_public_key(s, sl, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineCertificateFingerprint(cCert) -> sha256 hex (what you PIN)
fn ring_CertFp(p: *anyopaque) callconv(.c) void {
    const s: [*]const u8 = @ptrCast(gs(p, 1));
    const sl: usize = @intCast(gss(p, 1));
    var buf: [64]u8 = undefined;
    const n = x509.x509_fingerprint(s, sl, &buf);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineCertificateDescribe(cCert) -> "subject|notBefore|notAfter"
fn ring_CertDescribe(p: *anyopaque) callconv(.c) void {
    const s: [*]const u8 = @ptrCast(gs(p, 1));
    const sl: usize = @intCast(gss(p, 1));
    var buf: [1024]u8 = undefined;
    const n = x509.x509_describe(s, sl, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineSamlMetadata(cXml) -> "entityID|ssoUrl|certificateBase64"
fn ring_SamlMetadata(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const xl: usize = @intCast(gss(p, 1));
    var buf: [8192]u8 = undefined;
    const n = xmldsig.saml_metadata(x, xl, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// ── RSA keys + RS256 signing ─────────────────────────────────

// StzEngineRsaKeyPair(nBits) -> "privateKeyPem|n|e"
fn ring_RsaKeyPair(p: *anyopaque) callconv(.c) void {
    const bits: u32 = @intFromFloat(gn(p, 1));
    var buf: [16384]u8 = undefined;
    const n = x509.rsa_keypair(bits, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineRsaPublicKey(cPrivateKeyPem) -> "n|e" (base64url)
fn ring_RsaPublic(p: *anyopaque) callconv(.c) void {
    const k: [*]const u8 = @ptrCast(gs(p, 1));
    const kl: usize = @intCast(gss(p, 1));
    var buf: [2048]u8 = undefined;
    const n = x509.rsa_public_from_key(k, kl, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineRsaSign(cMessage, cPrivateKeyPem) -> base64url RS256 signature
fn ring_RsaSign(p: *anyopaque) callconv(.c) void {
    const m: [*]const u8 = @ptrCast(gs(p, 1));
    const ml: usize = @intCast(gss(p, 1));
    const k: [*]const u8 = @ptrCast(gs(p, 2));
    const kl: usize = @intCast(gss(p, 2));
    var buf: [1400]u8 = undefined;
    const n = x509.rsa_sign(m, ml, k, kl, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// StzEngineSamlSignRsa(cUnsignedAssertionXml, cPrivateKeyPem) -> signed XML.
// The bridge is where xmldsig (XML) and x509 (mbedTLS keys) meet, so neither
// module has to know about the other.
fn ring_SamlSignRsa(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const xl: usize = @intCast(gss(p, 1));
    const k: [*]const u8 = @ptrCast(gs(p, 2));
    const kl: usize = @intCast(gss(p, 2));
    const alg = "http://www.w3.org/2001/04/xmldsig-more#rsa-sha256";
    var buf: [65536]u8 = undefined;
    const n = xmldsig.saml_sign_with(x, xl, k, kl, alg.ptr, alg.len, &x509.rsa_sign, &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// ── general XML (what stzXml sits on) ────────────────────────

fn ring_XmlValid(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    rn(p, @floatFromInt(xmlmod.xml_valid(x, @intCast(gss(p, 1)))));
}

fn ring_XmlRoot(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    var buf: [256]u8 = undefined;
    const n = xmlmod.xml_root(x, @intCast(gss(p, 1)), &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

fn ring_XmlText(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const q: [*]const u8 = @ptrCast(gs(p, 2));
    var buf: [16384]u8 = undefined;
    const n = xmlmod.xml_text(x, @intCast(gss(p, 1)), q, @intCast(gss(p, 2)), &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

fn ring_XmlAttr(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const q: [*]const u8 = @ptrCast(gs(p, 2));
    const a: [*]const u8 = @ptrCast(gs(p, 3));
    var buf: [8192]u8 = undefined;
    const n = xmlmod.xml_attr(x, @intCast(gss(p, 1)), q, @intCast(gss(p, 2)), a, @intCast(gss(p, 3)), &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

fn ring_XmlNamespace(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const q: [*]const u8 = @ptrCast(gs(p, 2));
    var buf: [1024]u8 = undefined;
    const n = xmlmod.xml_namespace(x, @intCast(gss(p, 1)), q, @intCast(gss(p, 2)), &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

fn ring_XmlCount(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const q: [*]const u8 = @ptrCast(gs(p, 2));
    rn(p, @floatFromInt(xmlmod.xml_count(x, @intCast(gss(p, 1)), q, @intCast(gss(p, 2)))));
}

fn ring_XmlChildren(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    const q: [*]const u8 = @ptrCast(gs(p, 2));
    var buf: [16384]u8 = undefined;
    const n = xmlmod.xml_children(x, @intCast(gss(p, 1)), q, @intCast(gss(p, 2)), &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

fn ring_XmlPretty(p: *anyopaque) callconv(.c) void {
    const x: [*]const u8 = @ptrCast(gs(p, 1));
    var buf: [65536]u8 = undefined;
    const n = xmlmod.xml_pretty(x, @intCast(gss(p, 1)), &buf, buf.len);
    if (n > 0) rs2(p, &buf, @intCast(n)) else rs2(p, &buf, 0);
}

// --- secret cells (COMPASS-KERN-07, see secret_cell.zig) ---------------------

fn strArg(p: *anyopaque, n: c_int) []const u8 {
    const ptr: [*]const u8 = @ptrCast(gs(p, n));
    return ptr[0..@intCast(gss(p, n))];
}

fn cellArg(p: *anyopaque, n: c_int) ?*cell.Cell {
    const raw = R.getHandleOrRaise(p, n, "secret") orelse return null;
    return @ptrCast(@alignCast(raw));
}

fn retCell(p: *anyopaque, c: ?*cell.Cell) void {
    if (c == null) return R.ring_vm_error(p, "secret: the engine could not allocate a cell");
    R.retHandle(p, @ptrCast(c));
}

// StzEngineSecretHold(cValue) -> id; the caller's own copy is the caller's to drop
fn ring_SecretHold(p: *anyopaque) callconv(.c) void {
    retCell(p, cell.hold(strArg(p, 1)));
}

// StzEngineSecretHoldEnv(cVarName) -> id; an unset variable holds the empty text.
// The value goes from the environment to the cell and never through Ring.
fn ring_SecretHoldEnv(p: *anyopaque) callconv(.c) void {
    const a = std.heap.c_allocator;
    const v = std.process.getEnvVarOwned(a, strArg(p, 1)) catch {
        retCell(p, cell.hold(""));
        return;
    };
    defer a.free(v);
    defer std.crypto.secureZero(u8, v);
    retCell(p, cell.hold(v));
}

// StzEngineSecretHoldFile(cPath) -> id, surrounding whitespace trimmed; raises
// when the file cannot be read
fn ring_SecretHoldFile(p: *anyopaque) callconv(.c) void {
    const a = std.heap.c_allocator;
    const data = std.fs.cwd().readFileAlloc(a, strArg(p, 1), 1 << 20) catch
        return R.ring_vm_error(p, "secret: the file source could not be read");
    defer a.free(data);
    defer std.crypto.secureZero(u8, data);
    retCell(p, cell.hold(std.mem.trim(u8, data, " \t\r\n")));
}

// StzEngineSecretHoldRandomHex(nBytes) -> id holding 2n hex characters made in the cell
fn ring_SecretHoldRandomHex(p: *anyopaque) callconv(.c) void {
    const n = gn(p, 1);
    if (n < 1 or n > 1024) return R.ring_vm_error(p, "secret: random size must be 1..1024 bytes");
    retCell(p, cell.holdRandomHex(@intFromFloat(n)));
}

// StzEngineSecretReveal(id) -> the value, as a Ring string
fn ring_SecretReveal(p: *anyopaque) callconv(.c) void {
    const c = cellArg(p, 1) orelse return rs2(p, "", 0);
    const v = cell.value(c);
    rs2(p, v.ptr, @intCast(v.len));
}

// StzEngineSecretSize(id) -> bytes held; raises for a released secret
fn ring_SecretSize(p: *anyopaque) callconv(.c) void {
    const c = cellArg(p, 1) orelse return rn(p, 0);
    rn(p, @floatFromInt(c.len));
}

// StzEngineSecretEquals(id, cCandidate) -> 1/0, in time that does not depend
// on where the two first differ
fn ring_SecretEquals(p: *anyopaque) callconv(.c) void {
    const c = cellArg(p, 1) orelse return rn(p, 0);
    rn(p, if (cell.ctEqual(cell.value(c), strArg(p, 2))) 1 else 0);
}

// StzEngineSecureEquals(cA, cB) -> 1/0, the same comparison for two Ring strings
fn ring_SecureEquals(p: *anyopaque) callconv(.c) void {
    rn(p, if (cell.ctEqual(strArg(p, 1), strArg(p, 2))) 1 else 0);
}

// a cell for a question that has an honest answer when the secret is gone:
// a released id resolves to nothing instead of raising
fn cellOrNull(p: *anyopaque, n: c_int) ?*cell.Cell {
    if (R.ring_vm_api_isnumber(p, n) == 0) return null;
    const raw = R.resolveHandle(gn(p, n)) orelse return null;
    return @ptrCast(@alignCast(raw));
}

// StzEngineSecretIsLocked(id) -> 1 locked in RAM, 0 not (or released), -1 the OS cannot say
fn ring_SecretIsLocked(p: *anyopaque) callconv(.c) void {
    const c = cellOrNull(p, 1) orelse return rn(p, 0);
    rn(p, @floatFromInt(cell.osSaysLocked(c)));
}

// StzEngineSecretRelease(id) -> bytes still non-zero after the wipe (0); every
// copy of the id goes stale. A released or null id releases nothing and answers
// 0, so a second release -- from a copy, or after a store wiped the value -- is
// harmless.
fn ring_SecretRelease(p: *anyopaque) callconv(.c) void {
    const c = cellOrNull(p, 1) orelse return rn(p, 0);
    R.releaseParam(p, 1);
    rn(p, @floatFromInt(cell.release(c)));
}

fn ring_SecretLastResidueBefore(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(cell.lastResidueBefore()));
}

fn ring_SecretLastResidueAfter(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(cell.lastResidueAfter()));
}

fn ring_SecretLive(p: *anyopaque) callconv(.c) void {
    rn(p, @floatFromInt(cell.liveCount()));
}

// StzEngineSecretCompareRatio(id, cA, cB, nRounds, nPer, bPlain) -> the median
// over nRounds of time(cB)/time(cA), nPer comparisons each; ~1 for a constant-time
// comparison whatever cA and cB are
fn ring_SecretCompareRatio(p: *anyopaque) callconv(.c) void {
    const c = cellArg(p, 1) orelse return rn(p, 0);
    const rounds = gn(p, 4);
    const per = gn(p, 5);
    if (rounds < 1 or per < 1) return rn(p, 0);
    rn(p, cell.medianRatio(cell.value(c), strArg(p, 2), strArg(p, 3), @intFromFloat(rounds), @intFromFloat(per), gn(p, 6) == 1));
}

pub const regs = [_]R.Reg{
    .{ .name = "stzenginesecretcompareratio", .func = &ring_SecretCompareRatio },
    .{ .name = "stzenginesecrethold", .func = &ring_SecretHold },
    .{ .name = "stzenginesecretholdenv", .func = &ring_SecretHoldEnv },
    .{ .name = "stzenginesecretholdfile", .func = &ring_SecretHoldFile },
    .{ .name = "stzenginesecretholdrandomhex", .func = &ring_SecretHoldRandomHex },
    .{ .name = "stzenginesecretreveal", .func = &ring_SecretReveal },
    .{ .name = "stzenginesecretsize", .func = &ring_SecretSize },
    .{ .name = "stzenginesecretequals", .func = &ring_SecretEquals },
    .{ .name = "stzenginesecureequals", .func = &ring_SecureEquals },
    .{ .name = "stzenginesecretislocked", .func = &ring_SecretIsLocked },
    .{ .name = "stzenginesecretrelease", .func = &ring_SecretRelease },
    .{ .name = "stzenginesecretlastresiduebefore", .func = &ring_SecretLastResidueBefore },
    .{ .name = "stzenginesecretlastresidueafter", .func = &ring_SecretLastResidueAfter },
    .{ .name = "stzenginesecretlive", .func = &ring_SecretLive },
    .{ .name = "stzenginecryptosha256", .func = &ring_Sha256 },
    .{ .name = "stzenginecryptohmacsha256", .func = &ring_HmacSha256 },
    .{ .name = "stzenginecryptomd5", .func = &ring_Md5 },
    .{ .name = "stzenginecryptocrc32", .func = &ring_Crc32 },
    .{ .name = "stzenginecryptofnv32", .func = &ring_Fnv32 },
    .{ .name = "stzenginecryptofnv64", .func = &ring_Fnv64 },
    .{ .name = "stzenginecryptoconstequal", .func = &ring_ConstEqual },
    .{ .name = "stzenginecryptopbkdf2", .func = &ring_Pbkdf2 },
    .{ .name = "stzenginecryptoargon2idhash", .func = &ring_Argon2idHash },
    .{ .name = "stzenginecryptoargon2idverify", .func = &ring_Argon2idVerify },
    .{ .name = "stzenginecryptoseal", .func = &ring_AeadSeal },
    .{ .name = "stzenginecryptohexencode", .func = &ring_HexEncode },
    .{ .name = "stzenginecryptohexdecode", .func = &ring_HexDecode },
    .{ .name = "stzenginecryptoopen", .func = &ring_AeadOpen },
    .{ .name = "stzenginecryptorandomhex", .func = &ring_RandomHex },
    .{ .name = "stzenginecryptototp", .func = &ring_Totp },
    .{ .name = "stzenginecryptoverifyes256", .func = &ring_VerifyEs256 },
    .{ .name = "stzenginecryptoverifyrs256", .func = &ring_VerifyRs256 },
    .{ .name = "stzenginecryptob64urldecode", .func = &ring_B64UrlDecode },
    .{ .name = "stzenginecryptoes256keypair", .func = &ring_Es256KeyPair },
    .{ .name = "stzenginecryptosignes256", .func = &ring_SignEs256 },
    .{ .name = "stzenginecryptoverifyes384", .func = &ring_VerifyEs384 },
    .{ .name = "stzenginecryptoes384keypair", .func = &ring_Es384KeyPair },
    .{ .name = "stzenginecryptosignes384", .func = &ring_SignEs384 },
    .{ .name = "stzenginewebauthnparseattestation", .func = &ring_WaParseAtt },
    .{ .name = "stzenginewebauthnverify", .func = &ring_WaVerify },
    .{ .name = "stzenginewebauthnparseauthdata", .func = &ring_WaParseAuthData },
    .{ .name = "stzenginewebauthnmakecredential", .func = &ring_WaMakeCred },
    .{ .name = "stzenginewebauthnmakeassertion", .func = &ring_WaMakeAssertion },
    .{ .name = "stzenginesamlverify", .func = &ring_SamlVerify },
    .{ .name = "stzenginesamlsign", .func = &ring_SamlSign },
    .{ .name = "stzenginecertificatekey", .func = &ring_CertKey },
    .{ .name = "stzenginecertificatefingerprint", .func = &ring_CertFp },
    .{ .name = "stzenginecertificatedescribe", .func = &ring_CertDescribe },
    .{ .name = "stzenginesamlmetadata", .func = &ring_SamlMetadata },
    .{ .name = "stzenginersakeypair", .func = &ring_RsaKeyPair },
    .{ .name = "stzenginersapublickey", .func = &ring_RsaPublic },
    .{ .name = "stzenginersasign", .func = &ring_RsaSign },
    .{ .name = "stzenginesamlsignrsa", .func = &ring_SamlSignRsa },
    .{ .name = "stzenginexmlvalid", .func = &ring_XmlValid },
    .{ .name = "stzenginexmlroot", .func = &ring_XmlRoot },
    .{ .name = "stzenginexmltext", .func = &ring_XmlText },
    .{ .name = "stzenginexmlattr", .func = &ring_XmlAttr },
    .{ .name = "stzenginexmlnamespace", .func = &ring_XmlNamespace },
    .{ .name = "stzenginexmlcount", .func = &ring_XmlCount },
    .{ .name = "stzenginexmlchildren", .func = &ring_XmlChildren },
    .{ .name = "stzenginexmlpretty", .func = &ring_XmlPretty },
};

pub fn registerAll(pState: *anyopaque) void {
    R.registerAll(pState, &regs);
}
