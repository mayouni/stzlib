//! TR8 inherited tours (roadmap P5; TESTOOR_PROTOCOL_3.md 6.14): the library's tours walked against a platform's own
//! entry, and judged against the library's own verdicts.
//!
//! A platform built on the library -- a binding of its names in another runtime, a fork, a release pinned to an older
//! commit -- inherits the library's promises. It should keep the claims the library keeps. So the library's tours are
//! walked again with their load of the library pointed at the platform's entry, and each claim is set beside the
//! library's own verdict for it:
//!
//!   - **held**: kept by the library and by the platform;
//!   - **broken**: kept by the library, not by the platform -- a promise the platform inherited and does not keep, and a
//!     finding of the court;
//!   - **gained**: not kept by the library, kept by the platform;
//!   - **same**: kept by neither, in the same state;
//!   - **moved**: kept by neither, in another state (diverged on one, unreached on the other);
//!   - **missing**: in the library's logbook and not in the platform's (its tour did not run, or no longer holds it).
//!
//! Two commands, as for mutation: `testoor inherit` writes the copy (each tour's load of the library's entry, matched by
//! its file name, made a load of the subject's; every other file copied as it is), `testoor walk` walks it as any folder,
//! and `testoor inherited` compares the two logbooks. A tour with no load of the library is copied and named: nothing in
//! it is the library's to inherit.
//!
//! Pure Zig: it links no language runtime.

const std = @import("std");
const Allocator = std.mem.Allocator;
const testing = std.testing;
const J = @import("testoor_json.zig");
const T = @import("testoor_text.zig");

// ── the copy ─────────────────────────────────────────────────

/// the path a `load "..."` line names, or null when the line is no load
pub fn loadPath(line: []const u8) ?[]const u8 {
    const t = std.mem.trim(u8, line, " \t\r");
    if (!std.ascii.startsWithIgnoreCase(t, "load ")) return null;
    const rest = std.mem.trimLeft(u8, t[5..], " \t");
    if (rest.len < 2) return null;
    const q = rest[0];
    if (q != '"' and q != '\'') return null;
    const close = std.mem.indexOfScalarPos(u8, rest, 1, q) orelse return null;
    return rest[1..close];
}

pub const Rewritten = struct { text: []const u8, loads: usize };

/// a tour's source with every load of a file named `library` (its name compared without case, any folder before it)
/// made a load of `subject`; the line ends and every other line kept
pub fn rewrite(a: Allocator, source: []const u8, library: []const u8, subject: []const u8) !Rewritten {
    var b = T.Buf.init(a);
    var n: usize = 0;
    var it = std.mem.splitScalar(u8, source, '\n');
    var first = true;
    while (it.next()) |line| {
        if (!first) try b.c('\n');
        first = false;
        if (loadPath(line)) |path| {
            const base = std.fs.path.basename(path);
            if (std.ascii.eqlIgnoreCase(base, library)) {
                const cr = line.len > 0 and line[line.len - 1] == '\r';
                const indent_end = std.mem.indexOfNone(u8, line, " \t") orelse 0;
                try b.s(line[0..indent_end]);
                try b.s("load \"");
                try b.s(subject);
                try b.s("\"");
                if (cr) try b.c('\r');
                n += 1;
                continue;
            }
        }
        try b.s(line);
    }
    return .{ .text = try b.done(), .loads = n };
}

// ── the comparison ───────────────────────────────────────────

pub const Kind = enum {
    held,
    broken,
    gained,
    same,
    moved,
    missing,

    pub fn name(k: Kind) []const u8 {
        return @tagName(k);
    }
};

pub const Row = struct { tour: []const u8, stop: []const u8, claim: []const u8, line: i64, was: []const u8, now: []const u8, kind: Kind };

pub const Compared = struct {
    rows: []const Row,
    counts: [6]usize,
    /// the tours of the library's logbook the subject's logbook does not hold
    tours_missing: []const []const u8,
    /// each tour's ending, on the library and on the subject, where they differ
    endings: []const [3][]const u8,
};

const Seen = struct { state: []const u8, used: bool = false };

fn strOf(v: J.Value, key: []const u8) []const u8 {
    return if (v.get(key)) |x| x.str_() else "";
}

/// a tour's file below the folder its logbook walked (`root`), with forward slashes: the library's
/// `base/test/string/x.haro` and the copy's `D:/copy/x.haro` are both `x.haro`
pub fn below(a: Allocator, file: []const u8, root: []const u8) ![]const u8 {
    const f = try a.dupe(u8, file);
    for (f) |*ch| {
        if (ch.* == '\\') ch.* = '/';
    }
    const r = try a.dupe(u8, root);
    for (r) |*ch| {
        if (ch.* == '\\') ch.* = '/';
    }
    const rt = std.mem.trimRight(u8, r, "/");
    if (rt.len > 0 and f.len > rt.len and std.mem.startsWith(u8, f, rt) and f[rt.len] == '/') return f[rt.len + 1 ..];
    return f;
}

fn findTour(a: Allocator, tours: []const J.Value, root: []const u8, file: []const u8) !?J.Value {
    for (tours) |t| {
        if (std.mem.eql(u8, try below(a, strOf(t, "file"), root), file)) return t;
    }
    return null;
}

/// The claims of the library's logbook beside the subject's: each claim by its tour, its stop and its text, the n-th
/// claim of one text matched with the n-th of the same text.
pub fn compare(a: Allocator, lib: J.Value, sub: J.Value) !Compared {
    const none: []const J.Value = &.{};
    const lt = if (lib.get("tours")) |x| x.items() else none;
    const st = if (sub.get("tours")) |x| x.items() else none;
    var rows: std.ArrayList(Row) = .empty;
    var counts = [_]usize{ 0, 0, 0, 0, 0, 0 };
    var missing_tours: std.ArrayList([]const u8) = .empty;
    var endings: std.ArrayList([3][]const u8) = .empty;
    const lroot = strOf(lib, "root");
    const sroot = strOf(sub, "root");
    for (lt) |t| {
        const file = try below(a, strOf(t, "file"), lroot);
        const other = try findTour(a, st, sroot, file);
        if (other == null) try missing_tours.append(a, file);
        if (other) |o| {
            if (!std.mem.eql(u8, strOf(t, "end"), strOf(o, "end"))) try endings.append(a, .{ file, strOf(t, "end"), strOf(o, "end") });
        }
        // the subject's claims of this tour, by stop and text, each used once
        var theirs = std.StringHashMap(std.ArrayList(Seen)).init(a);
        if (other) |o| {
            for (if (o.get("stops")) |x| x.items() else none) |s| {
                for (if (s.get("claims")) |x| x.items() else none) |c| {
                    const key = try std.fmt.allocPrint(a, "{s}\x00{s}", .{ strOf(s, "title"), strOf(c, "claim") });
                    const gop = try theirs.getOrPut(key);
                    if (!gop.found_existing) gop.value_ptr.* = .empty;
                    try gop.value_ptr.append(a, .{ .state = strOf(c, "state") });
                }
            }
        }
        for (if (t.get("stops")) |x| x.items() else none) |s| {
            for (if (s.get("claims")) |x| x.items() else none) |c| {
                const was = strOf(c, "state");
                const key = try std.fmt.allocPrint(a, "{s}\x00{s}", .{ strOf(s, "title"), strOf(c, "claim") });
                var now: []const u8 = "";
                if (theirs.getPtr(key)) |list| {
                    for (list.items) |*x| {
                        if (!x.used) {
                            x.used = true;
                            now = x.state;
                            break;
                        }
                    }
                }
                const kw = std.mem.eql(u8, was, "kept");
                const kn = std.mem.eql(u8, now, "kept");
                const kind: Kind = if (now.len == 0) .missing else if (kw and kn) .held else if (kw) .broken else if (kn) .gained else if (std.mem.eql(u8, was, now)) .same else .moved;
                counts[@intFromEnum(kind)] += 1;
                try rows.append(a, .{ .tour = file, .stop = strOf(s, "title"), .claim = strOf(c, "claim"), .line = if (c.get("line")) |x| x.int_() else 0, .was = was, .now = now, .kind = kind });
            }
        }
    }
    return .{ .rows = rows.items, .counts = counts, .tours_missing = missing_tours.items, .endings = endings.items };
}

/// the record: the counts by kind, the tours missing and the endings that differ, each claim that is not held, and a
/// finding in the court's rule shape for each broken one
pub fn recordJson(a: Allocator, c: Compared, library: []const u8, subject: []const u8) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"inherited\",\"protocol\":3,\"library\":");
    try b.js(library);
    try b.s(",\"subject\":");
    try b.js(subject);
    try b.s(",\"counts\":{");
    inline for (std.meta.fields(Kind), 0..) |f, k| {
        if (k > 0) try b.c(',');
        try b.c('"');
        try b.s(f.name);
        try b.s("\":");
        try b.int(@intCast(c.counts[k]));
    }
    try b.s("},\"tours_missing\":[");
    for (c.tours_missing, 0..) |f, k| {
        if (k > 0) try b.c(',');
        try b.js(f);
    }
    try b.s("],\"endings\":[");
    for (c.endings, 0..) |e, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"tour\":");
        try b.js(e[0]);
        try b.s(",\"library\":");
        try b.js(e[1]);
        try b.s(",\"subject\":");
        try b.js(e[2]);
        try b.c('}');
    }
    try b.s("],\"claims\":[");
    var k: usize = 0;
    for (c.rows) |r| {
        if (r.kind == .held) continue;
        if (k > 0) try b.c(',');
        k += 1;
        try b.s("{\"tour\":");
        try b.js(r.tour);
        try b.s(",\"stop\":");
        try b.js(r.stop);
        try b.s(",\"claim\":");
        try b.js(r.claim);
        try b.s(",\"line\":");
        try b.int(r.line);
        try b.s(",\"library\":");
        try b.js(r.was);
        try b.s(",\"subject\":");
        try b.js(r.now);
        try b.s(",\"kind\":");
        try b.js(r.kind.name());
        try b.c('}');
    }
    try b.s("],\"findings\":[");
    k = 0;
    for (c.rows) |r| {
        if (r.kind != .broken) continue;
        if (k > 0) try b.c(',');
        k += 1;
        try b.s("{\"rule\":\"testoor-inherited-broken\",\"subject\":");
        try b.js(r.tour);
        try b.s(",\"where\":");
        try b.js(try std.fmt.allocPrint(a, "{s}:{d}", .{ r.tour, r.line }));
        try b.s(",\"severity\":\"warning\",\"message\":");
        try b.js(try std.fmt.allocPrint(a, "the library keeps \"{s}\" and the subject's walk reads it {s}", .{ r.claim, r.now }));
        try b.c('}');
    }
    try b.s("]}\n");
    return b.done();
}

// ── tests ────────────────────────────────────────────────────

test "a load of the library made a load of the subject, every other line kept" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    try testing.expectEqualStrings("../../stzBase.ring", loadPath("load \"../../stzBase.ring\"").?);
    try testing.expectEqualStrings("x.haro", loadPath("  LOAD 'x.haro'  # a comment").?);
    try testing.expect(loadPath("? \"load this\"") == null);
    const src = "load \"../../stzBase.ring\"\r\nload \"../_narrated.haro\"\r\n\tload \"../../STZBASE.RING\"\r\nThen(\"x\", 1, 1)\r\n";
    const r = try rewrite(a, src, "stzBase.ring", "../../platform/entry.haro");
    try testing.expectEqual(@as(usize, 2), r.loads);
    try testing.expectEqualStrings("load \"../../platform/entry.haro\"\r\nload \"../_narrated.haro\"\r\n\tload \"../../platform/entry.haro\"\r\nThen(\"x\", 1, 1)\r\n", r.text);
    const none = try rewrite(a, "Then(\"x\", 1, 1)\n", "stzBase.ring", "p.haro");
    try testing.expectEqual(@as(usize, 0), none.loads);
}

test "a tour named by its path below its logbook's root" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    try testing.expectEqualStrings("string/x.haro", try below(a, "base/test/string/x.haro", "base/test"));
    try testing.expectEqualStrings("x.haro", try below(a, "D:\\copy\\x.haro", "D:/copy/"));
    try testing.expectEqualStrings("other/x.haro", try below(a, "other/x.haro", "base/test"));
}

test "the library's verdicts beside the subject's: held, broken, gained, same, moved and missing" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const lib = try J.parse(a,
        \\{"root":"lib/test","tours":[{"file":"lib/test/s/a.haro","end":"finished","stops":[{"title":"one","claims":[
        \\{"claim":"x","line":3,"state":"kept"},{"claim":"y","line":4,"state":"kept"},{"claim":"z","line":5,"state":"diverged"},
        \\{"claim":"w","line":6,"state":"diverged"},{"claim":"v","line":7,"state":"diverged"},{"claim":"x","line":8,"state":"kept"}]}]},
        \\{"file":"lib/test/s/gone.haro","end":"finished","stops":[{"title":"g","claims":[{"claim":"q","line":2,"state":"kept"}]}]}]}
    );
    const sub = try J.parse(a,
        \\{"root":"D:/copy","tours":[{"file":"D:/copy/s/a.haro","end":"broke","stops":[{"title":"one","claims":[
        \\{"claim":"x","line":3,"state":"kept"},{"claim":"y","line":4,"state":"diverged"},{"claim":"z","line":5,"state":"kept"},
        \\{"claim":"w","line":6,"state":"diverged"},{"claim":"v","line":7,"state":"unreached"},{"claim":"x","line":8,"state":"unreached"}]}]}]}
    );
    const c = try compare(a, lib, sub);
    // held x(3); broken y, x(8); gained z; same w; moved v; missing q
    try testing.expectEqual(@as(usize, 1), c.counts[@intFromEnum(Kind.held)]);
    try testing.expectEqual(@as(usize, 2), c.counts[@intFromEnum(Kind.broken)]);
    try testing.expectEqual(@as(usize, 1), c.counts[@intFromEnum(Kind.gained)]);
    try testing.expectEqual(@as(usize, 1), c.counts[@intFromEnum(Kind.same)]);
    try testing.expectEqual(@as(usize, 1), c.counts[@intFromEnum(Kind.moved)]);
    try testing.expectEqual(@as(usize, 1), c.counts[@intFromEnum(Kind.missing)]);
    try testing.expectEqual(@as(usize, 1), c.tours_missing.len);
    try testing.expectEqual(@as(usize, 1), c.endings.len);
    const j = try recordJson(a, c, "lib.json", "sub.json");
    try testing.expect(std.mem.indexOf(u8, j, "\"counts\":{\"held\":1,\"broken\":2,\"gained\":1,\"same\":1,\"moved\":1,\"missing\":1}") != null);
    try testing.expect(std.mem.indexOf(u8, j, "\"where\":\"s/a.haro:8\"") != null);
    try testing.expect(std.mem.indexOf(u8, j, "{\"tour\":\"s/a.haro\",\"library\":\"finished\",\"subject\":\"broke\"}") != null);
}
