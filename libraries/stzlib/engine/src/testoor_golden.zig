//! A golden case, judged again (TESTOOR_PROTOCOL_3.md 6.20). A case is a folder that holds what a face read of one tour
//! (`record.json`), what the tour printed (`output.txt`) and how it ended (`meta.json`), with the verdict a person checked
//! once, written two ways (`expected.json`, `expected.txt`); a case of protocol 2 or 3 may also hold the graph it is
//! judged against (`graph.json`, `names.txt`) and a registry of perceptions (`perceptions.json`). The golden harness
//! (testoor_golden_test.zig) holds the core to every case under base/testoor/golden/ each time its tests run; `testoor
//! golden DIR` judges the cases of any folder the same way, so a person can watch the comparison and read a difference.

const std = @import("std");
const T = @import("testoor_text.zig");
const J = @import("testoor_json.zig");
const V = @import("testoor_verdict.zig");
const L = @import("testoor_logbook.zig");
const G = @import("testoor_graph.zig");
const Pc = @import("testoor_perception.zig");

const Allocator = std.mem.Allocator;

/// a file of a case, its carriage returns removed as the reference's reader removes them
pub fn readCaseFile(a: Allocator, base: []const u8, name: []const u8) ![]u8 {
    const path = try std.fs.path.join(a, &.{ base, name });
    const raw = try std.fs.cwd().readFileAlloc(a, path, 64 * 1024 * 1024);
    return T.removeCr(a, raw);
}

fn readOpt(a: Allocator, base: []const u8, name: []const u8) !?[]u8 {
    return readCaseFile(a, base, name) catch |e| {
        if (e == error.FileNotFound) return null;
        return e;
    };
}

/// a folder is a judge case when it holds the three inputs
pub fn isCase(a: Allocator, base: []const u8) bool {
    for ([_][]const u8{ "record.json", "output.txt", "meta.json" }) |n| {
        const path = std.fs.path.join(a, &.{ base, n }) catch return false;
        std.fs.cwd().access(path, .{}) catch return false;
    }
    return true;
}

/// ONE tour, judged from the case's inputs; a case that carries a graph.json and a names.txt (protocol 2) is judged
/// against them, and one that carries perceptions.json judges its claims a person settles by that registry
pub fn judge(a: Allocator, base: []const u8) !V.Tour {
    const rec = try V.recordFromValue(a, try J.parse(a, try readCaseFile(a, base, "record.json")));
    var meta = try V.metaFromValue(a, try J.parse(a, try readCaseFile(a, base, "meta.json")));
    if (try readOpt(a, base, "graph.json")) |gt| {
        meta.graph = try G.fromValue(a, try J.parse(a, gt));
    }
    if (try readOpt(a, base, "names.txt")) |nt| {
        var names: std.ArrayList([]const u8) = .empty;
        for (try T.splitLines(a, nt)) |ln| if (ln.len != 0) try names.append(a, ln);
        meta.names = names.items;
    }
    if (try readOpt(a, base, "perceptions.json")) |pt| {
        const reg = try a.create(Pc.Registry);
        reg.* = try Pc.parse(a, pt);
        meta.perceptions = reg;
    }
    const lines = try V.linesFromText(a, try readCaseFile(a, base, "output.txt"));
    return V.verdict(a, rec, lines, meta);
}

/// the verdict as the two expected files write it: the tour's record as JSON, and its account for a person
pub const Written = struct { json: []const u8, prose: []const u8 };

pub fn written(a: Allocator, tour: V.Tour) !Written {
    var jb = T.Buf.init(a);
    try L.tourJson(&jb, tour);
    try jb.c('\n');
    var pb = T.Buf.init(a);
    try L.tourProse(&pb, tour);
    try pb.c('\n');
    return .{ .json = try jb.done(), .prose = try pb.done() };
}

/// where two texts part: the first line that differs (1-based), and that line in each; null when they are the same
pub const Difference = struct { line: usize, stored: []const u8, now: []const u8 };

pub fn firstDifference(a: Allocator, stored: []const u8, now: []const u8) !?Difference {
    if (std.mem.eql(u8, stored, now)) return null;
    const ss = try T.splitLines(a, stored);
    const ns = try T.splitLines(a, now);
    var i: usize = 0;
    while (i < ss.len and i < ns.len) : (i += 1) {
        if (!std.mem.eql(u8, ss[i], ns[i])) return .{ .line = i + 1, .stored = ss[i], .now = ns[i] };
    }
    return .{ .line = i + 1, .stored = if (i < ss.len) ss[i] else "(no line)", .now = if (i < ns.len) ns[i] else "(no line)" };
}

/// One case judged again and set against its stored verdict: the first difference in `expected.txt`, the account a
/// person reads, then in `expected.json`, or none.
pub const Checked = struct { file: []const u8 = "", diff: ?Difference = null };

pub fn check(a: Allocator, base: []const u8) !Checked {
    const w = try written(a, try judge(a, base));
    if (try firstDifference(a, try readCaseFile(a, base, "expected.txt"), w.prose)) |d| return .{ .file = "expected.txt", .diff = d };
    if (try firstDifference(a, try readCaseFile(a, base, "expected.json"), w.json)) |d| return .{ .file = "expected.json", .diff = d };
    return .{};
}

// ── tests ────────────────────────────────────────────────────

const testing = std.testing;

test "where two verdicts part: the first line that differs, and none when they are the same" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    try testing.expect((try firstDifference(a, "a\nb\n", "a\nb\n")) == null);
    const d = (try firstDifference(a, "KEPT x\n  claim one  true\n", "KEPT x\n  claim one  different\n")).?;
    try testing.expectEqual(@as(usize, 2), d.line);
    try testing.expectEqualStrings("  claim one  true", d.stored);
    try testing.expectEqualStrings("  claim one  different", d.now);
    const e = (try firstDifference(a, "a\n", "a\nb\n")).?;
    try testing.expectEqual(@as(usize, 2), e.line);
    try testing.expectEqualStrings("b", e.now);
}
