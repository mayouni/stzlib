//! V3 of the evidence ladder (TESTOOR_EVIDENCE_LADDER.md; TESTOOR_PROTOCOL_3.md 6.17): grade 4 over the schedules of the
//! declared weather. A weather declared without a tick has its tick picked by the seed, 1 to 6 (testoor_clock.zig), so one
//! walk tries one schedule and a race between two kills is found only by the seed that happens to make them meet. Here
//! every schedule of `picks` picks up to `depth` is walked -- the world takes its picks from TESTOOR_SCHEDULE -- and a
//! tour kept on every one has its claims EXHAUSTED inside the bound; one schedule not kept refutes it, and the first in
//! order, which is the smallest, is named.
//!
//! Pure Zig: it links no language runtime; the walks are the runner's.

const std = @import("std");
const Allocator = std.mem.Allocator;
const testing = std.testing;
const T = @import("testoor_text.zig");

/// the most schedules one exhaustion walks: depth^picks beyond it is refused, not sampled
pub const max_schedules: usize = 4096;

/// how many schedules `picks` picks up to `depth` make, or null past the bound
pub fn count(picks: usize, depth: usize) ?usize {
    var n: usize = 1;
    for (0..picks) |_| {
        n = std.math.mul(usize, n, depth) catch return null;
        if (n > max_schedules) return null;
    }
    return n;
}

/// the k-th schedule (0-based) in order, the first pick varying slowest: [1,1], [1,2], ..., [depth,depth]
pub fn nth(a: Allocator, k: usize, picks: usize, depth: usize) ![]u32 {
    const out = try a.alloc(u32, picks);
    var x = k;
    var i: usize = picks;
    while (i > 0) {
        i -= 1;
        out[i] = @intCast(x % depth + 1);
        x /= depth;
    }
    return out;
}

/// "3,1" as the world reads it
pub fn text(a: Allocator, s: []const u32) ![]const u8 {
    var b = T.Buf.init(a);
    for (s, 0..) |v, i| {
        if (i > 0) try b.c(',');
        try b.int(@intCast(v));
    }
    return b.done();
}

pub const Walked = struct { schedule: []const u32, state: []const u8, verdict: []const u8 };

pub fn recordJson(a: Allocator, tour: []const u8, picks: usize, depth: usize, seed: f64, ws: []const Walked) ![]u8 {
    var kept: usize = 0;
    for (ws) |w| {
        if (std.mem.eql(u8, w.state, "kept")) kept += 1;
    }
    const of = count(picks, depth) orelse 0;
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"exhaustion\",\"protocol\":3,\"tour\":");
    try b.js(tour);
    try b.s(",\"picks\":");
    try b.int(@intCast(picks));
    try b.s(",\"depth\":");
    try b.int(@intCast(depth));
    try b.s(",\"seed\":");
    try b.num(seed);
    try b.s(",\"of\":");
    try b.int(@intCast(of));
    try b.s(",\"tried\":");
    try b.int(@intCast(ws.len));
    try b.s(",\"kept\":");
    try b.int(@intCast(kept));
    // grade 4 only when every schedule of the bound was walked and kept
    try b.s(",\"grade\":");
    if (ws.len == of and kept == of and of > 0) try b.s("4") else try b.s("null");
    try b.s(",\"first_counterexample\":");
    var first: ?Walked = null;
    for (ws) |w| {
        if (!std.mem.eql(u8, w.state, "kept")) {
            first = w;
            break;
        }
    }
    if (first) |f| {
        try b.c('[');
        for (f.schedule, 0..) |v, i| {
            if (i > 0) try b.c(',');
            try b.int(@intCast(v));
        }
        try b.c(']');
    } else try b.s("null");
    try b.s(",\"counterexamples\":[");
    var n: usize = 0;
    for (ws) |w| {
        if (std.mem.eql(u8, w.state, "kept")) continue;
        if (n > 0) try b.c(',');
        n += 1;
        try b.s("{\"schedule\":[");
        for (w.schedule, 0..) |v, i| {
            if (i > 0) try b.c(',');
            try b.int(@intCast(v));
        }
        try b.s("],\"state\":");
        try b.js(w.state);
        try b.s(",\"verdict\":");
        try b.js(w.verdict);
        try b.c('}');
    }
    try b.s("]}\n");
    return b.done();
}

test "the schedules of picks up to a depth, in order, and the bound" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    try testing.expectEqual(@as(?usize, 9), count(2, 3));
    try testing.expectEqual(@as(?usize, 1), count(0, 6));
    try testing.expectEqual(@as(?usize, null), count(7, 6)); // 279,936 is past the bound
    try testing.expectEqualStrings("1,1", try text(a, try nth(a, 0, 2, 3)));
    try testing.expectEqualStrings("1,2", try text(a, try nth(a, 1, 2, 3)));
    try testing.expectEqualStrings("2,1", try text(a, try nth(a, 3, 2, 3)));
    try testing.expectEqualStrings("3,3", try text(a, try nth(a, 8, 2, 3)));
}

test "exhausted when every schedule is walked and kept; else the first counterexample, the smallest" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    var ws: std.ArrayList(Walked) = .empty;
    for (0..4) |k| {
        const s = try nth(a, k, 2, 2);
        try ws.append(a, .{ .schedule = s, .state = if (s[0] == s[1]) "diverged" else "kept", .verdict = "" });
    }
    const j = try recordJson(a, "race.haro", 2, 2, 5, ws.items);
    try testing.expect(std.mem.indexOf(u8, j, "\"of\":4,\"tried\":4,\"kept\":2,\"grade\":null,\"first_counterexample\":[1,1]") != null);
    var all: std.ArrayList(Walked) = .empty;
    for (0..4) |k| try all.append(a, .{ .schedule = try nth(a, k, 2, 2), .state = "kept", .verdict = "" });
    const j2 = try recordJson(a, "race.haro", 2, 2, 5, all.items);
    try testing.expect(std.mem.indexOf(u8, j2, "\"grade\":4,\"first_counterexample\":null") != null);
    // a bound walked only in part is no grade
    const j3 = try recordJson(a, "race.haro", 2, 2, 5, all.items[0..3]);
    try testing.expect(std.mem.indexOf(u8, j3, "\"grade\":null") != null);
}
