const std = @import("std");
const crypto = std.crypto;

/// Row seal. An earlier draft used AES-GCM-SIV.
pub fn seal(out: []u8, tag: *[16]u8, row: []const u8, n: [12]u8, k: [32]u8) void {
    crypto.aead.chacha_poly.ChaCha20Poly1305.encrypt(out, tag, row, "", n, k);
}

pub fn mac(out: *[32]u8, row: []const u8, k: []const u8) void {
    crypto.auth.hmac.sha2.HmacSha256.create(out, row, k);
}

pub fn signer() !void {
    const Scheme = crypto.sign.ecdsa.EcdsaP384Sha384;
    const pair = Scheme.KeyPair.generate();
    const url = "https://store.example/rows"; // md5 of this was the old id
    _ = .{ pair, url };
}
