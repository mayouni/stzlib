//! Rung 4 of TESTOOR_ON_HARO.md (the Principal, 2026-12-02: "Agreed, start rung 4"): what can make two runs differ,
//! named for every function, with nobody writing it.
//!
//! Testoor's fourth principle says: write down what changes between two runs. In Haro the checker knows, for each
//! function, whether it touches the world in its own lines (`haro check --facts`: `impure`, with the call and the line),
//! and it follows no call. Testoor's graph follows them. Together they name every function that can make two runs differ,
//! by what, and through which chain of calls: `Twice` calls `Rolled`, which calls `Random()`, so `Twice` varies by
//! chance, through `Rolled`.
//!
//! What the facts name, sorted in two. A SOURCE is something read from outside the program, so two runs can differ: the
//! clock (Clock, Date, Time, EpochTime), chance (Random), a file (Read, FRead, FOpen), a person's input (Input), another
//! program (System), code loaded while running (Eval, LoadLib, LoadLibFile). An EFFECT is something the program does to the
//! outside: it prints, writes a file (Write, FWrite, Remove), or writes a global. A reason of any other wording is kept
//! as it is written and counted as a source, so nothing the checker says is lost.
//!
//! Two bounds, each said in the record:
//!   * the facts give ONE reason a function, the first met: a function whose reason is an effect may also read a source
//!     the facts do not list (measured: a function that prints, then reads the clock, says "prints"). Such a function is
//!     `may_vary`, never "cannot vary";
//!   * a function that calls by a name built while running (an OPEN node of the graph) can reach anything: a caller of an
//!     open node may vary by a call the graph cannot follow.
//!
//! Pure Zig: it links no language runtime.

const std = @import("std");
const Allocator = std.mem.Allocator;
const testing = std.testing;
const T = @import("testoor_text.zig");
const J = @import("testoor_json.zig");
const G = @import("testoor_graph.zig");

pub const Kind = struct { name: []const u8, source: bool };

const by_call = [_]struct { call: []const u8, kind: Kind }{
    .{ .call = "clock", .kind = .{ .name = "the clock", .source = true } },
    .{ .call = "date", .kind = .{ .name = "the clock", .source = true } },
    .{ .call = "time", .kind = .{ .name = "the clock", .source = true } },
    .{ .call = "epochtime", .kind = .{ .name = "the clock", .source = true } },
    .{ .call = "random", .kind = .{ .name = "chance", .source = true } },
    .{ .call = "read", .kind = .{ .name = "a file", .source = true } },
    .{ .call = "fread", .kind = .{ .name = "a file", .source = true } },
    .{ .call = "fopen", .kind = .{ .name = "a file", .source = true } },
    .{ .call = "input", .kind = .{ .name = "a person's input", .source = true } },
    .{ .call = "system", .kind = .{ .name = "another program", .source = true } },
    .{ .call = "eval", .kind = .{ .name = "code loaded while running", .source = true } },
    .{ .call = "loadlib", .kind = .{ .name = "code loaded while running", .source = true } },
    .{ .call = "loadlibfile", .kind = .{ .name = "code loaded while running", .source = true } },
    .{ .call = "write", .kind = .{ .name = "writes a file", .source = false } },
    .{ .call = "fwrite", .kind = .{ .name = "writes a file", .source = false } },
    .{ .call = "remove", .kind = .{ .name = "writes a file", .source = false } },
};

/// what one reason of the checker means: "calls Clock()" is the clock, a source; "prints" is an effect
pub fn kindOf(why: []const u8) Kind {
    const w = T.trimSp(why);
    if (T.startsWith(w, "calls ")) {
        var name = w[6..];
        if (std.mem.indexOfScalar(u8, name, '(')) |k| name = name[0..k];
        for (by_call) |e| if (std.ascii.eqlIgnoreCase(e.call, name)) return e.kind;
        return .{ .name = w, .source = true };
    }
    if (std.mem.eql(u8, w, "prints")) return .{ .name = "prints", .source = false };
    if (std.mem.eql(u8, w, "writes a global")) return .{ .name = "writes a global", .source = false };
    return .{ .name = w, .source = true };
}

/// a function the checker found impure, joined to its node of the graph
pub const Seed = struct { id: []const u8, why: []const u8, line: i64, kind: Kind };

pub const Seeds = struct {
    seeds: []const Seed,
    /// impure functions of the facts with no node in the graph (named, never dropped silently)
    unjoined: []const []const u8,
};

/// The impure functions of `haro check --facts`, each joined to the graph by its id: `class.name` for a method, `name`
/// for a function, compared under the graph's fold.
pub fn seedsFromFacts(a: Allocator, facts: J.Value, g: G.Graph) !Seeds {
    var seeds: std.ArrayList(Seed) = .empty;
    var unjoined: std.ArrayList([]const u8) = .empty;
    const fs = facts.get("functions") orelse return error.NotFacts;
    for (fs.items()) |f| {
        const imp = f.get("impure") orelse continue;
        const name = (f.get("name") orelse continue).str_();
        const class = if (f.get("class")) |c| c.str_() else "";
        const id = if (class.len > 0) try std.fmt.allocPrint(a, "{s}.{s}", .{ class, name }) else name;
        const why = if (imp.get("why")) |x| x.str_() else "";
        const line = if (imp.get("line")) |x| x.int_() else 0;
        if (g.indexOf(id)) |k| {
            try seeds.append(a, .{ .id = g.nodes[k].id, .why = why, .line = line, .kind = kindOf(why) });
        } else try unjoined.append(a, id);
    }
    return .{ .seeds = seeds.items, .unjoined = unjoined.items };
}

/// one way a function can make two runs differ: the kind, the chain of calls from the function to the one that touches
/// the world (the function itself first), and what that one calls
pub const Way = struct { kind: []const u8, source: bool, chain: []const []const u8, why: []const u8, line: i64 };

pub const Fn = struct {
    id: []const u8,
    ways: []const Way,
    /// its own reason is an effect, and the facts give one reason: a source of its own may be unlisted
    may_vary: bool = false,
    /// it reaches a call by a name built while running: it may vary by a call the graph cannot follow
    open_reach: bool = false,
    open_by: []const []const u8 = &.{},
};

pub const Result = struct {
    subject: []const u8,
    functions: usize,
    complete: bool,
    why: []const u8,
    /// every function with at least one way, a doubt, or an open reach; in the graph's order
    listed: []const Fn,
    unjoined: []const []const u8,
};

fn isFunction(n: G.Node) bool {
    return !G.isTop(n);
}

/// Callers first: from each node that touches the world, every node that reaches it, by the shortest chain of calls,
/// one chain a kind. Each kind is a walk backwards over the graph's edges from all its seeds at once.
pub fn compute(a: Allocator, g: G.Graph, seeds: Seeds) !Result {
    const ix = try G.ixOf(a, g);
    const n = g.nodes.len;
    var ways = try a.alloc(std.ArrayList(Way), n);
    for (ways) |*w| w.* = .empty;
    var may = try a.alloc(bool, n);
    @memset(may, false);
    var open_by = try a.alloc(?[]const []const u8, n);
    @memset(open_by, null);

    // the kinds, in the order first met
    var kinds: std.ArrayList(Kind) = .empty;
    for (seeds.seeds) |s| {
        var seen = false;
        for (kinds.items) |k| if (std.mem.eql(u8, k.name, s.kind.name)) {
            seen = true;
        };
        if (!seen) try kinds.append(a, s.kind);
        if (!s.kind.source) if (g.indexOf(s.id)) |k| {
            may[k] = true;
        };
    }

    const next = try a.alloc(?usize, n); // the callee one step nearer the seed
    const seed_of = try a.alloc(?usize, n); // which seed the chain ends at
    var queue: std.ArrayList(usize) = .empty;
    for (kinds.items) |kind| {
        @memset(next, null);
        @memset(seed_of, null);
        queue.clearRetainingCapacity();
        for (seeds.seeds, 0..) |s, si| {
            if (!std.mem.eql(u8, s.kind.name, kind.name)) continue;
            const k = g.indexOf(s.id) orelse continue;
            if (seed_of[k] != null) continue;
            seed_of[k] = si;
            try queue.append(a, k);
        }
        var head: usize = 0;
        while (head < queue.items.len) : (head += 1) {
            const cur = queue.items[head];
            for (G.edgesInto(ix, g, g.nodes[cur].id)) |ei| {
                const caller = g.indexOf(g.edges[ei].from) orelse continue;
                if (seed_of[caller] != null) continue;
                seed_of[caller] = seed_of[cur];
                next[caller] = cur;
                try queue.append(a, caller);
            }
        }
        for (queue.items) |k| {
            var chain: std.ArrayList([]const u8) = .empty;
            var c: ?usize = k;
            while (c) |x| : (c = next[x]) try chain.append(a, g.nodes[x].id);
            const s = seeds.seeds[seed_of[k].?];
            try ways[k].append(a, .{ .kind = kind.name, .source = kind.source, .chain = chain.items, .why = s.why, .line = s.line });
        }
    }

    // the callers of an open node: they may vary by a call the graph cannot follow
    @memset(next, null);
    var reached = try a.alloc(bool, n);
    @memset(reached, false);
    queue.clearRetainingCapacity();
    for (g.nodes, 0..) |nd, k| if (nd.open) {
        reached[k] = true;
        try queue.append(a, k);
    };
    var head: usize = 0;
    while (head < queue.items.len) : (head += 1) {
        const cur = queue.items[head];
        for (G.edgesInto(ix, g, g.nodes[cur].id)) |ei| {
            const caller = g.indexOf(g.edges[ei].from) orelse continue;
            if (reached[caller]) continue;
            reached[caller] = true;
            next[caller] = cur;
            try queue.append(a, caller);
        }
    }
    for (queue.items) |k| {
        var chain: std.ArrayList([]const u8) = .empty;
        var c: ?usize = k;
        while (c) |x| : (c = next[x]) try chain.append(a, g.nodes[x].id);
        open_by[k] = chain.items;
    }

    var listed: std.ArrayList(Fn) = .empty;
    var count: usize = 0;
    for (g.nodes, 0..) |nd, k| {
        if (!isFunction(nd)) continue;
        count += 1;
        if (ways[k].items.len == 0 and !may[k] and open_by[k] == null) continue;
        try listed.append(a, .{ .id = nd.id, .ways = ways[k].items, .may_vary = may[k], .open_reach = open_by[k] != null, .open_by = open_by[k] orelse &.{} });
    }
    return .{ .subject = g.subject, .functions = count, .complete = g.complete, .why = g.why, .listed = listed.items, .unjoined = seeds.unjoined };
}

/// how many functions vary by each source kind, and the other counts, for the summary line
pub const Tally = struct { kind: []const u8, n: usize };

pub fn tally(a: Allocator, r: Result) ![]const Tally {
    var out: std.ArrayList(Tally) = .empty;
    for (r.listed) |f| for (f.ways) |w| {
        if (!w.source) continue;
        var found = false;
        for (out.items) |*t| if (std.mem.eql(u8, t.kind, w.kind)) {
            t.n += 1;
            found = true;
        };
        if (!found) try out.append(a, .{ .kind = w.kind, .n = 1 });
    };
    return out.items;
}

pub fn varyCount(r: Result) usize {
    var n: usize = 0;
    for (r.listed) |f| {
        for (f.ways) |w| if (w.source) {
            n += 1;
            break;
        };
    }
    return n;
}

pub fn recordJson(a: Allocator, r: Result) ![]u8 {
    return recordJsonWith(a, r, null);
}

pub fn recordJsonWith(a: Allocator, r: Result, tours: ?[]const TourVary) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"varies\",\"protocol\":3,\"subject\":");
    try b.js(r.subject);
    try b.s(",\"functions\":");
    try b.int(@intCast(r.functions));
    try b.s(",\"vary\":");
    try b.int(@intCast(varyCount(r)));
    try b.s(",\"complete\":");
    try b.s(if (r.complete) "true" else "false");
    try b.s(",\"why\":");
    try b.js(r.why);
    try b.s(",\"bounds\":[\"the checker's facts give one reason a function, the first met: a function whose reason is an effect is may_vary\",\"a caller of a call by a name built while running may vary by a call the graph cannot follow: open_reach\"]");
    try b.s(",\"by_kind\":{");
    for (try tally(a, r), 0..) |t, i| {
        if (i > 0) try b.c(',');
        try b.js(t.kind);
        try b.c(':');
        try b.int(@intCast(t.n));
    }
    try b.s("},\"listed\":[");
    for (r.listed, 0..) |f, i| {
        if (i > 0) try b.c(',');
        try b.s("{\"id\":");
        try b.js(f.id);
        try b.s(",\"ways\":[");
        for (f.ways, 0..) |w, j| {
            if (j > 0) try b.c(',');
            try b.s("{\"kind\":");
            try b.js(w.kind);
            try b.s(",\"source\":");
            try b.s(if (w.source) "true" else "false");
            try b.s(",\"why\":");
            try b.js(w.why);
            try b.s(",\"line\":");
            try b.int(w.line);
            try b.s(",\"chain\":[");
            for (w.chain, 0..) |c, k| {
                if (k > 0) try b.c(',');
                try b.js(c);
            }
            try b.s("]}");
        }
        try b.s("],\"may_vary\":");
        try b.s(if (f.may_vary) "true" else "false");
        try b.s(",\"open_reach\":");
        try b.s(if (f.open_reach) "true" else "false");
        if (f.open_reach) {
            try b.s(",\"open_by\":[");
            for (f.open_by, 0..) |c, k| {
                if (k > 0) try b.c(',');
                try b.js(c);
            }
            try b.c(']');
        }
        try b.c('}');
    }
    try b.s("],\"unjoined\":[");
    for (r.unjoined, 0..) |u, i| {
        if (i > 0) try b.c(',');
        try b.js(u);
    }
    try b.c(']');
    if (tours) |tv| try toursJson(&b, tv);
    try b.s("}\n");
    return b.done();
}

/// one tour of a run, and the functions that can vary which it reached: what the tour must say it controls
pub const Reached = struct { kind: []const u8, functions: []const []const u8 };
pub const TourVary = struct {
    file: []const u8,
    seed: ?f64,
    weather: []const []const u8,
    reached: []const Reached,
    may: []const []const u8,
    open: []const []const u8,
    /// what the tour said it controls, read from the record's `controls`
    clock: []const u8 = "",
    seed_set: bool = false,
    /// the kinds it reached and does not control, each with why
    uncontrolled: []const Uncontrolled = &.{},
};

pub const Uncontrolled = struct { kind: []const u8, why: []const u8, functions: []const []const u8 };

/// whether a tour controls a kind it reached, and why not when it does not
pub fn controlOf(kind: []const u8, clock: []const u8, seed_set: bool) ?[]const u8 {
    if (std.mem.eql(u8, kind, "chance")) return if (seed_set) null else "it set no seed";
    if (std.mem.eql(u8, kind, "the clock")) return if (std.mem.eql(u8, clock, "frozen") or std.mem.eql(u8, clock, "stepped")) null else "it set no clock";
    return "nothing in Testoor's protocol sets it yet";
}

/// For each tour of a run's record (a logbook whose tours carry `nodes`, the functions each reached, protocol 2), the
/// functions it ran (evidence `observed`) that can make two runs differ, grouped by kind, beside the seed and the
/// interruptions the record keeps for it. It judges nothing: which kinds a tour controls is not yet in the protocol (a
/// clock a tour sets prints no line), so the record says what each tour reached and leaves the verdict to a later rung.
pub fn toursReached(a: Allocator, r: Result, g: G.Graph, log: J.Value) ![]const TourVary {
    var out: std.ArrayList(TourVary) = .empty;
    const tours = log.get("tours") orelse return out.items;
    for (tours.items()) |t| {
        var kinds: std.ArrayList([]const u8) = .empty;
        var fns: std.ArrayList(std.ArrayList([]const u8)) = .empty;
        var may: std.ArrayList([]const u8) = .empty;
        var open: std.ArrayList([]const u8) = .empty;
        if (t.get("nodes")) |ns| for (ns.items()) |nv| {
            if (!std.mem.eql(u8, if (nv.get("evidence")) |e| e.str_() else "", "observed")) continue;
            const id = (nv.get("id") orelse continue).str_();
            for (r.listed) |f| {
                if (!G.sameId(g.fold, f.id, id)) continue;
                for (f.ways) |w| {
                    if (!w.source) continue;
                    var k: ?usize = null;
                    for (kinds.items, 0..) |kn, i| if (std.mem.eql(u8, kn, w.kind)) {
                        k = i;
                    };
                    if (k == null) {
                        try kinds.append(a, w.kind);
                        try fns.append(a, .empty);
                        k = kinds.items.len - 1;
                    }
                    try fns.items[k.?].append(a, f.id);
                }
                if (f.may_vary) try may.append(a, f.id);
                if (f.open_reach) try open.append(a, f.id);
            }
        };
        var reached: std.ArrayList(Reached) = .empty;
        for (kinds.items, fns.items) |kn, fl| try reached.append(a, .{ .kind = kn, .functions = fl.items });
        var weather: std.ArrayList([]const u8) = .empty;
        if (t.get("weather")) |wv| for (wv.items()) |x| try weather.append(a, x.str_());
        var clock: []const u8 = "";
        var seed_set = false;
        if (t.get("controls")) |cv| {
            if (cv.get("clock")) |c| clock = c.str_();
            if (cv.get("seed")) |sv| seed_set = sv.truthy();
        }
        var unc: std.ArrayList(Uncontrolled) = .empty;
        for (reached.items) |rc| if (controlOf(rc.kind, clock, seed_set)) |why| try unc.append(a, .{ .kind = rc.kind, .why = why, .functions = rc.functions });
        const seed: ?f64 = if (t.get("seed")) |sv| switch (sv) {
            .num => |n| n,
            else => null,
        } else null;
        try out.append(a, .{ .file = if (t.get("file")) |f| f.str_() else "", .seed = seed, .weather = weather.items, .reached = reached.items, .may = may.items, .open = open.items, .clock = clock, .seed_set = seed_set, .uncontrolled = unc.items });
    }
    return out.items;
}

fn idList(b: *T.Buf, xs: []const []const u8) !void {
    try b.c('[');
    for (xs, 0..) |x, k| {
        if (k > 0) try b.c(',');
        try b.js(x);
    }
    try b.c(']');
}

pub fn toursJson(b: *T.Buf, tv: []const TourVary) !void {
    try b.s(",\"tours\":[");
    for (tv, 0..) |t, i| {
        if (i > 0) try b.c(',');
        try b.s("{\"file\":");
        try b.js(t.file);
        try b.s(",\"seed\":");
        if (t.seed) |sd| try b.num(sd) else try b.s("null");
        try b.s(",\"weather\":");
        try idList(b, t.weather);
        try b.s(",\"reached\":[");
        for (t.reached, 0..) |rc, k| {
            if (k > 0) try b.c(',');
            try b.s("{\"kind\":");
            try b.js(rc.kind);
            try b.s(",\"functions\":");
            try idList(b, rc.functions);
            try b.c('}');
        }
        try b.s("],\"controls\":{\"clock\":");
        if (t.clock.len > 0) try b.js(t.clock) else try b.s("null");
        try b.s(",\"seed\":");
        try b.s(if (t.seed_set) "1" else "0");
        try b.s("},\"uncontrolled\":[");
        for (t.uncontrolled, 0..) |u, k| {
            if (k > 0) try b.c(',');
            try b.s("{\"kind\":");
            try b.js(u.kind);
            try b.s(",\"why\":");
            try b.js(u.why);
            try b.s(",\"functions\":");
            try idList(b, u.functions);
            try b.c('}');
        }
        try b.s("],\"may_vary\":");
        try idList(b, t.may);
        try b.s(",\"open_reach\":");
        try idList(b, t.open);
        try b.c('}');
    }
    try b.c(']');
}

// ── tests ────────────────────────────────────────────────────

const graph_text =
    \\{"subject":"kinds.haro","language":"haro","fold":"ascii","complete":true,
    \\ "nodes":[{"id":"Stamped","kind":"function"},{"id":"Rolled","kind":"function"},{"id":"Twice","kind":"function"},
    \\  {"id":"Report","kind":"function"},{"id":"Both","kind":"function"},{"id":"Pure","kind":"function"},
    \\  {"id":"Dispatch","kind":"function","open":true},{"id":"UsesDispatch","kind":"function"},
    \\  {"id":"Box.Draw","kind":"method"}],
    \\ "edges":[{"from":"Twice","to":"Rolled","kind":"call"},{"from":"Report","to":"Twice","kind":"call"},
    \\  {"from":"Report","to":"Stamped","kind":"call"},{"from":"UsesDispatch","to":"Dispatch","kind":"call"},
    \\  {"from":"Box.Draw","to":"Report","kind":"call"}]}
;

const facts_text =
    \\{"format":"haro-check-facts/1","functions":[
    \\ {"name":"Stamped","class":null,"impure":{"why":"calls Clock()","line":4}},
    \\ {"name":"Rolled","class":null,"impure":{"why":"calls Random()","line":12}},
    \\ {"name":"Twice","class":null},
    \\ {"name":"Both","class":null,"impure":{"why":"prints","line":43}},
    \\ {"name":"Pure","class":null},
    \\ {"name":"Gone","class":null,"impure":{"why":"calls Read()","line":1}}]}
;

test "a reason of the checker, sorted: a source makes two runs differ, an effect touches the outside" {
    try testing.expectEqualStrings("the clock", kindOf("calls Clock()").name);
    try testing.expectEqualStrings("the clock", kindOf("calls EpochTime()").name);
    try testing.expect(kindOf("calls Random()").source);
    try testing.expectEqualStrings("a file", kindOf("calls Read()").name);
    try testing.expectEqualStrings("another program", kindOf("calls System()").name);
    try testing.expect(!kindOf("calls Write()").source);
    try testing.expect(!kindOf("prints").source);
    try testing.expect(!kindOf("writes a global").source);
    // a wording the table does not know is kept as written, and counted as a source: nothing is lost
    const odd = kindOf("calls Teleport()");
    try testing.expectEqualStrings("calls Teleport()", odd.name);
    try testing.expect(odd.source);
}

test "the facts followed on the graph: every caller varies, by what, through which chain" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const g = try G.fromValue(a, try J.parse(a, graph_text));
    const sd = try seedsFromFacts(a, try J.parse(a, facts_text), g);
    try testing.expectEqual(@as(usize, 3), sd.seeds.len);
    try testing.expectEqual(@as(usize, 1), sd.unjoined.len);
    try testing.expectEqualStrings("Gone", sd.unjoined[0]);
    const r = try compute(a, g, sd);
    try testing.expectEqual(@as(usize, 9), r.functions);
    var twice: ?Fn = null;
    var report: ?Fn = null;
    var draw: ?Fn = null;
    var both: ?Fn = null;
    for (r.listed) |f| {
        if (std.mem.eql(u8, f.id, "Twice")) twice = f;
        if (std.mem.eql(u8, f.id, "Report")) report = f;
        if (std.mem.eql(u8, f.id, "Box.Draw")) draw = f;
        if (std.mem.eql(u8, f.id, "Both")) both = f;
        try testing.expect(!std.mem.eql(u8, f.id, "Pure"));
    }
    // Twice is not marked by the checker; the graph names it, through Rolled
    try testing.expectEqual(@as(usize, 1), twice.?.ways.len);
    try testing.expectEqualStrings("chance", twice.?.ways[0].kind);
    try testing.expectEqual(@as(usize, 2), twice.?.ways[0].chain.len);
    try testing.expectEqualStrings("Rolled", twice.?.ways[0].chain[1]);
    try testing.expectEqualStrings("calls Random()", twice.?.ways[0].why);
    // Report varies two ways; a method that calls it, three calls away from Random
    try testing.expectEqual(@as(usize, 2), report.?.ways.len);
    var three: usize = 0;
    for (draw.?.ways) |w| if (std.mem.eql(u8, w.kind, "chance")) {
        three = w.chain.len;
    };
    try testing.expectEqual(@as(usize, 4), three);
    // a function whose one listed reason is an effect is a doubt, never "cannot vary"
    try testing.expect(both.?.may_vary);
    try testing.expectEqual(@as(usize, 5), varyCount(r)); // Stamped, Rolled, Twice, Report and Box.Draw vary
}

test "a caller of a call by a name built while running may vary by a call the graph cannot follow" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const g = try G.fromValue(a, try J.parse(a, graph_text));
    const r = try compute(a, g, try seedsFromFacts(a, try J.parse(a, facts_text), g));
    var uses: ?Fn = null;
    for (r.listed) |f| if (std.mem.eql(u8, f.id, "UsesDispatch")) {
        uses = f;
    };
    try testing.expect(uses.?.open_reach);
    try testing.expectEqualStrings("Dispatch", uses.?.open_by[1]);
    const j = try recordJson(a, r);
    try testing.expect(std.mem.indexOf(u8, j, "\"by_kind\":{\"the clock\":3,\"chance\":4}") != null or std.mem.indexOf(u8, j, "\"by_kind\":{\"chance\":4,\"the clock\":3}") != null);
}

test "each tour of a run, and the functions that can vary which it reached" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const g = try G.fromValue(a, try J.parse(a, graph_text));
    const r = try compute(a, g, try seedsFromFacts(a, try J.parse(a, facts_text), g));
    const log =
        \\{"tours":[{"file":"t1.haro","seed":5,"weather":[],"nodes":[{"id":"twice","evidence":"observed","hits":2},
        \\  {"id":"Stamped","evidence":"mentioned","hits":0},{"id":"Pure","evidence":"observed","hits":1}]},
        \\ {"file":"t2.haro","seed":7,"weather":["child_killed@3"],"nodes":[{"id":"Box.Draw","evidence":"observed","hits":1}]}]}
    ;
    const tv = try toursReached(a, r, g, try J.parse(a, log));
    try testing.expectEqual(@as(usize, 2), tv.len);
    // a mention is not a reach, and a pure function varies by nothing: t1 reached chance through Twice, under the fold
    try testing.expectEqual(@as(usize, 1), tv[0].reached.len);
    try testing.expectEqualStrings("chance", tv[0].reached[0].kind);
    try testing.expectEqualStrings("Twice", tv[0].reached[0].functions[0]);
    try testing.expectEqual(@as(usize, 2), tv[1].reached.len);
    try testing.expectEqualStrings("child_killed@3", tv[1].weather[0]);
    const j = try recordJsonWith(a, r, tv);
    try testing.expect(std.mem.indexOf(u8, j, "\"tours\":[{\"file\":\"t1.haro\",\"seed\":5") != null);
}

test "a tour that reaches the clock and sets none is named; a seed it set controls chance" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const g = try G.fromValue(a, try J.parse(a, graph_text));
    const r = try compute(a, g, try seedsFromFacts(a, try J.parse(a, facts_text), g));
    const log =
        \\{"tours":[{"file":"set.haro","seed":5,"weather":[],"controls":{"clock":"stepped","seed":1},
        \\  "nodes":[{"id":"Report","evidence":"observed","hits":1}]},
        \\ {"file":"bare.haro","seed":5,"weather":[],"nodes":[{"id":"Report","evidence":"observed","hits":1}]}]}
    ;
    const tv = try toursReached(a, r, g, try J.parse(a, log));
    try testing.expectEqual(@as(usize, 0), tv[0].uncontrolled.len);
    try testing.expectEqual(@as(usize, 2), tv[1].uncontrolled.len);
    for (tv[1].uncontrolled) |u| {
        if (std.mem.eql(u8, u.kind, "chance")) try testing.expectEqualStrings("it set no seed", u.why);
        if (std.mem.eql(u8, u.kind, "the clock")) try testing.expectEqualStrings("it set no clock", u.why);
    }
    try testing.expect(controlOf("a file", "stepped", true) != null);
    try testing.expect(controlOf("the clock", "real", true) != null);
}
