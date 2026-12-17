// Fuzz harness for the STZM message plane's parser (stzm.zig) -- the frames a
// node reads from a peer BEFORE it knows who the peer is, unless the link is
// mutual TLS. RADAR-PRELOGINPARSE-01 (b), 2026-12-17: the inventory of parsers
// that read a request before the login check found HTTP, WebSocket and TLS
// fuzzed, and this one not.
//
// Built with safety checks ON (ReleaseSafe): any out-of-bounds read, integer
// overflow or bad slice inside the parser PANICS, failing `zig build
// fuzz-stzm`. A regression corpus of hostile headers and payloads, then
// PRNG-mutated frames whose header is valid often enough to reach the payload
// decoders of both encodings.

const std = @import("std");
const stzm = @import("stzm.zig");

// Every token a payload yields; each call consumes at least one byte, so the
// loop ends on any input.
fn drain(payload: []const u8, enc: stzm.Enc) void {
    var cur = stzm.Cursor{ .bytes = payload };
    var guard: usize = 0;
    while (!cur.done()) : (guard += 1) {
        if (guard > payload.len + 1) @panic("the cursor stopped consuming bytes");
        const before = cur.pos;
        const tok = cur.next(enc) catch return;
        if (cur.pos <= before) @panic("a token consumed no byte");
        if (cur.pos > payload.len) @panic("the cursor moved past the payload");
        switch (tok) {
            .str => |s| if (s.len > payload.len) @panic("a string longer than its payload"),
            else => {},
        }
    }
}

fn run(input: []const u8) void {
    _ = stzm.magicOk(input);
    if (stzm.frameLen(input)) |n| {
        if (n > input.len) @panic("frameLen returned a length past the buffer");
        if (n < stzm.HEADER_LEN) @panic("frameLen returned a length shorter than a header");
        const h = stzm.parseHeader(input) orelse @panic("a frame with no header");
        const payload = input[stzm.HEADER_LEN..n];
        if (payload.len != h.payload_len) @panic("the payload length disagrees with the header");
        drain(payload, .stzb);
        drain(payload, .msgpack);
    }
    // the decoders also meet bytes that never had a header
    drain(input, .stzb);
    drain(input, .msgpack);
}

fn frame(buf: []u8, flags: u8, payload: []const u8, declared: u32) []u8 {
    stzm.writeHeader(buf[0..stzm.HEADER_LEN], flags, declared, 7);
    @memcpy(buf[stzm.HEADER_LEN .. stzm.HEADER_LEN + payload.len], payload);
    return buf[0 .. stzm.HEADER_LEN + payload.len];
}

pub fn main() void {
    var fb: [512]u8 = undefined;
    // 1) regression corpus: the shapes of the Oracle XDB flaw (a length one
    //    past what is there, a length the header claims and the bytes deny)
    const raw = [_][]const u8{
        "",
        "S",
        "STZ",
        "STZM",
        "STZM\x01",
        "STZM\x02",
        "XTZM\x01",
        "\x02\xff\xff\xff\xff", // stzb string of length 2^32-1, no bytes
        "\x03\xff\xff\xff\xff", // stzb list of 2^32-1 values, none present
        "\x01\x00\x00", // stzb number cut short
        "\xdb\xff\xff\xff\xff", // msgpack str32 of 2^32-1
        "\xdd\xff\xff\xff\xff", // msgpack array32
        "\xd9", // msgpack str8 with no length byte
        "\xda\x00", // msgpack str16 cut short
        "\xcf\x00\x00", // msgpack u64 cut short
        "\xc1", // msgpack never-used tag
        "\xbf", // fixstr of 31 with nothing after
    };
    for (raw) |r| run(r);
    run(frame(&fb, 0, "", 0));
    run(frame(&fb, stzm.FLAG_MSGPACK, "\xa3abc", 4));
    run(frame(&fb, 0, "\x02\x05\x00\x00\x00ab", 7)); // a string claiming 5 bytes, 2 present
    run(frame(&fb, 0, "\x02\x05\x00\x00\x00ab", 0xffffffff)); // a frame claiming 4 GiB
    run(frame(&fb, 0xff, "\xff\xff\xff", 3));

    // 2) mutation fuzzing, seeded so a failure reproduces exactly
    var prng = std.Random.DefaultPrng.init(0x57A3_0517);
    const rand = prng.random();
    var buf: [4096]u8 = undefined;
    var iter: usize = 0;
    const rounds: usize = 1_000_000;
    while (iter < rounds) : (iter += 1) {
        const plen = rand.uintLessThan(usize, buf.len - stzm.HEADER_LEN);
        const payload = buf[stzm.HEADER_LEN .. stzm.HEADER_LEN + plen];
        for (payload) |*b| {
            b.* = switch (rand.uintLessThan(u8, 10)) {
                0 => 0x02, // stzb string tag
                1 => 0x03, // stzb list tag
                2 => 0xff,
                3 => 0x00,
                4 => 0xdb, // msgpack str32
                5 => 0xd9, // msgpack str8
                else => rand.int(u8),
            };
        }
        // most frames carry the true length, some a lie in either direction
        var declared: u32 = @intCast(plen);
        switch (rand.uintLessThan(u8, 8)) {
            0 => declared = rand.int(u32),
            1 => declared +%= 1,
            2 => declared -%= 1,
            else => {},
        }
        stzm.writeHeader(buf[0..stzm.HEADER_LEN], rand.int(u8), declared, rand.int(u64));
        if (rand.uintLessThan(u8, 16) == 0) buf[rand.uintLessThan(usize, 5)] = rand.int(u8); // a broken magic or version
        run(buf[0 .. stzm.HEADER_LEN + plen]);
    }
    std.debug.print("PASS: STZM frames: {d} corpus + {d} mutated inputs, both payload encodings, no crash / UB.\n", .{ raw.len + 5, rounds });
}
