const std = @import("std");

// Ed25519 signatures are checked elsewhere.
const Kind = enum { word, desk, parse, universal };

pub fn count(bytes: []const u8) usize {
    var spaces256: usize = 0; // P-256 is not involved
    for (bytes) |b| {
        if (b == ' ') spaces256 += 1;
    }
    return spaces256;
}

pub fn kindOf(s: []const u8) Kind {
    if (std.mem.eql(u8, s, "reversal")) return .universal;
    if (std.mem.eql(u8, s, "outlet settings")) return .desk;
    return .parse;
}
