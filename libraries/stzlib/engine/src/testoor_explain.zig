//! P7 the intelligence layer, which PROPOSES ONLY (roadmap P7; TESTOOR_PROTOCOL_3.md 6.16): what a red stop points at,
//! what the incidents of many runs say, and the map of a walk. Nothing here writes a logbook or changes a verdict: every
//! record is a proposal a person reads, and only a run gives a verdict.
//!
//! EXPLAIN A RED STOP. For each tour with a claim diverged or unreached: the claims, the line that walks the tour again
//! with its seed, and its suspects -- the functions the tour's source names and the walk ran -- each with its callers in
//! the graph, the promise its doc comment makes, and the last change to its file.
//!
//! INCIDENT MEMORY. Each run's claims kept as one line of a store, each tour by its path below the folder its run
//! walked; read back, a tour's history: how many runs, how
//! many red, the claims whose state changed from run to run (unsteady), the stops red in two runs or more (fragile), and
//! the tours in the order of their risk, the order to walk them first.
//!
//! THE COVERAGE MAP. The graph's files drawn as cells, each coloured by the worst state of the tours that ran its
//! functions -- kept, diverged, unreached, unjudged, unperceived -- or left white when no tour ran one: SVG, for a person.
//!
//! Pure Zig: it links no language runtime.

const std = @import("std");
const Allocator = std.mem.Allocator;
const testing = std.testing;
const J = @import("testoor_json.zig");
const T = @import("testoor_text.zig");
const G = @import("testoor_graph.zig");
const Rd = @import("testoor_reader.zig");
const In = @import("testoor_inherit.zig");

fn strOf(v: J.Value, key: []const u8) []const u8 {
    return if (v.get(key)) |x| x.str_() else "";
}

const none: []const J.Value = &.{};

fn itemsOf(v: J.Value, key: []const u8) []const J.Value {
    return if (v.get(key)) |x| x.items() else none;
}

fn isRed(state: []const u8) bool {
    return std.mem.eql(u8, state, "diverged") or std.mem.eql(u8, state, "unreached");
}

// ── explain ──────────────────────────────────────────────────

/// what the explainer reads outside the records: a source by its path, and the last change to a file
pub const Lookup = struct {
    ctx: *const anyopaque,
    source: *const fn (ctx: *const anyopaque, a: Allocator, file: []const u8) ?[]const u8,
    history: *const fn (ctx: *const anyopaque, a: Allocator, file: []const u8) ?[]const u8,
};

pub const Red = struct { stop: []const u8, claim: []const u8, line: i64, state: []const u8 };
pub const Suspect = struct { id: []const u8, file: []const u8, line: i64, callers: usize, promise: []const u8, last_change: []const u8 };
pub const Explained = struct { file: []const u8, state: []const u8, end: []const u8, seed: f64, replay: []const u8, red: []const Red, suspects: []const Suspect, named_not_run: usize };

/// the comment block right above a definition line, its lines joined: the promise the function's documentation makes
pub fn promiseAbove(a: Allocator, source: []const u8, line: i64) ![]const u8 {
    var ls: std.ArrayList([]const u8) = .empty;
    var it = std.mem.splitScalar(u8, source, '\n');
    while (it.next()) |l| try ls.append(a, std.mem.trimRight(u8, l, "\r"));
    if (line < 2 or line > ls.items.len) return "";
    var k: usize = @intCast(line - 2);
    var block: std.ArrayList([]const u8) = .empty;
    while (true) {
        const t = std.mem.trim(u8, ls.items[k], " \t");
        if (t.len == 0 or t[0] != '#') break;
        try block.append(a, std.mem.trim(u8, std.mem.trimLeft(u8, t, "#"), " "));
        if (k == 0) break;
        k -= 1;
    }
    std.mem.reverse([]const u8, block.items);
    // the first paragraph only: the sentence that says what it does
    var b = T.Buf.init(a);
    var first = true;
    for (block.items) |l| {
        if (l.len == 0 or l[0] == '@') break;
        if (!first) try b.c(' ');
        first = false;
        try b.s(l);
    }
    return b.done();
}

/// The red tours of a logbook, each with what it points at. `root` is the folder the logbook's tour paths start from.
pub fn explain(a: Allocator, log: J.Value, g: G.Graph, look: Lookup, max_suspects: usize) ![]const Explained {
    const ix = try G.ixOf(a, g);
    var out: std.ArrayList(Explained) = .empty;
    for (itemsOf(log, "tours")) |t| {
        var reds: std.ArrayList(Red) = .empty;
        for (itemsOf(t, "stops")) |s| {
            for (itemsOf(s, "claims")) |c| {
                if (isRed(strOf(c, "state"))) try reds.append(a, .{ .stop = strOf(s, "title"), .claim = strOf(c, "claim"), .line = if (c.get("line")) |x| x.int_() else 0, .state = strOf(c, "state") });
            }
        }
        if (reds.items.len == 0) continue;
        const file = strOf(t, "file");
        const seed: f64 = if (t.get("seed")) |x| x.num_() else 0;
        // the line that walks this tour again: its folder, its name as the suffix, its seed
        const dir = std.fs.path.dirname(file) orelse ".";
        const replay = try std.fmt.allocPrint(a, "testoor walk {s} --suffix {s} --seed {d}", .{ dir, std.fs.path.basename(file), @as(i64, @intFromFloat(seed)) });
        // the suspects: what the tour's source names and the walk ran
        var names = std.StringHashMap(void).init(a);
        if (look.source(look.ctx, a, file)) |src| {
            for (try Rd.namesOf(a, src)) |n| try names.put(try T.lowerAscii(a, n), {});
        }
        var sus: std.ArrayList(Suspect) = .empty;
        var named_not_run: usize = 0;
        for (itemsOf(t, "nodes")) |n| {
            const id = strOf(n, "id");
            const short = try T.lowerAscii(a, if (std.mem.lastIndexOfScalar(u8, id, '.')) |d| id[d + 1 ..] else id);
            if (!names.contains(short)) continue;
            if (!std.mem.eql(u8, strOf(n, "evidence"), "observed")) {
                named_not_run += 1;
                continue;
            }
            const at = g.indexOf(id) orelse continue;
            const node = g.nodes[at];
            var froms = std.StringHashMap(void).init(a);
            for (G.edgesInto(ix, g, node.id)) |k| try froms.put(g.edges[k].from, {});
            const src = look.source(look.ctx, a, node.file);
            try sus.append(a, .{
                .id = node.id,
                .file = node.file,
                .line = node.line,
                .callers = froms.count(),
                .promise = if (src) |x| try promiseAbove(a, x, node.line) else "",
                .last_change = look.history(look.ctx, a, node.file) orelse "",
            });
        }
        // the fewest callers first: a function few others call is nearer the claim than one everything calls
        std.mem.sort(Suspect, sus.items, {}, struct {
            fn lt(_: void, x: Suspect, y: Suspect) bool {
                if (x.callers != y.callers) return x.callers < y.callers;
                return std.ascii.lessThanIgnoreCase(x.id, y.id);
            }
        }.lt);
        const keep = @min(max_suspects, sus.items.len);
        try out.append(a, .{ .file = file, .state = strOf(t, "state"), .end = strOf(t, "end"), .seed = seed, .replay = replay, .red = reds.items, .suspects = sus.items[0..keep], .named_not_run = named_not_run });
    }
    return out.items;
}

pub fn explainJson(a: Allocator, ex: []const Explained, logbook: []const u8) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"explanation\",\"protocol\":3,\"proposes\":\"only: nothing here changes a verdict; walk the replay to see one\",\"logbook\":");
    try b.js(logbook);
    try b.s(",\"tours\":[");
    for (ex, 0..) |e, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"file\":");
        try b.js(e.file);
        try b.s(",\"state\":");
        try b.js(e.state);
        try b.s(",\"end\":");
        try b.js(e.end);
        try b.s(",\"seed\":");
        try b.num(e.seed);
        try b.s(",\"replay\":");
        try b.js(e.replay);
        try b.s(",\"red\":[");
        for (e.red, 0..) |r, i| {
            if (i > 0) try b.c(',');
            try b.s("{\"stop\":");
            try b.js(r.stop);
            try b.s(",\"claim\":");
            try b.js(r.claim);
            try b.s(",\"line\":");
            try b.int(r.line);
            try b.s(",\"state\":");
            try b.js(r.state);
            try b.c('}');
        }
        try b.s("],\"suspects\":[");
        for (e.suspects, 0..) |x, i| {
            if (i > 0) try b.c(',');
            try b.s("{\"id\":");
            try b.js(x.id);
            try b.s(",\"file\":");
            try b.js(x.file);
            try b.s(",\"line\":");
            try b.int(x.line);
            try b.s(",\"callers\":");
            try b.int(@intCast(x.callers));
            try b.s(",\"promise\":");
            try b.js(x.promise);
            try b.s(",\"last_change\":");
            try b.js(x.last_change);
            try b.c('}');
        }
        try b.s("],\"named_not_run\":");
        try b.int(@intCast(e.named_not_run));
        try b.c('}');
    }
    try b.s("]}\n");
    return b.done();
}

// ── incident memory ──────────────────────────────────────────

/// one run of a logbook as a line of the store: its stamp, seed, and each tour's state and red claims
pub fn incidentLine(a: Allocator, log: J.Value, logbook: []const u8, at: []const u8) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"at\":");
    try b.js(at);
    try b.s(",\"logbook\":");
    try b.js(logbook);
    try b.s(",\"seed\":");
    try b.num(if (log.get("seed")) |x| x.num_() else 0);
    try b.s(",\"tours\":[");
    const root = strOf(log, "root");
    for (itemsOf(log, "tours"), 0..) |t, k| {
        if (k > 0) try b.c(',');
        // a tour is known by its path below the folder its run walked, so one tour walked from two folders is one
        try b.s("{\"file\":");
        try b.js(try In.below(a, strOf(t, "file"), root));
        try b.s(",\"state\":");
        try b.js(strOf(t, "state"));
        try b.s(",\"end\":");
        try b.js(strOf(t, "end"));
        try b.s(",\"claims\":[");
        var n: usize = 0;
        for (itemsOf(t, "stops")) |s| {
            for (itemsOf(s, "claims")) |c| {
                if (n > 0) try b.c(',');
                n += 1;
                try b.s("[");
                try b.js(strOf(s, "title"));
                try b.c(',');
                try b.js(strOf(c, "claim"));
                try b.c(',');
                try b.js(strOf(c, "state"));
                try b.c(']');
            }
        }
        try b.s("]}");
    }
    try b.s("]}\n");
    return b.done();
}

pub const History = struct {
    file: []const u8,
    runs: usize,
    red_runs: usize,
    last_red: []const u8,
    /// claims whose state was not the same in every run that held them
    unsteady: []const []const u8,
    /// stops with a red claim in two runs or more
    fragile: []const []const u8,
    risk: usize,
};

/// the store read back: each tour's history, in the order of its risk (red runs count twice, an unsteady claim once)
pub fn histories(a: Allocator, store: []const u8) ![]const History {
    const Acc = struct {
        runs: usize = 0,
        red_runs: usize = 0,
        last_red: []const u8 = "",
        states: std.StringHashMap([]const u8),
        unsteady: std.StringHashMap(void),
        red_stops: std.StringHashMap(usize),
    };
    var by = std.StringHashMap(*Acc).init(a);
    var order: std.ArrayList([]const u8) = .empty;
    var it = std.mem.splitScalar(u8, store, '\n');
    while (it.next()) |line| {
        const l = std.mem.trim(u8, line, " \r\t");
        if (l.len == 0) continue;
        const run = J.parse(a, l) catch continue;
        const at = strOf(run, "at");
        for (itemsOf(run, "tours")) |t| {
            const file = strOf(t, "file");
            const acc = by.get(file) orelse blk: {
                const p = try a.create(Acc);
                p.* = .{ .states = std.StringHashMap([]const u8).init(a), .unsteady = std.StringHashMap(void).init(a), .red_stops = std.StringHashMap(usize).init(a) };
                try by.put(file, p);
                try order.append(a, file);
                break :blk p;
            };
            acc.runs += 1;
            var red = false;
            var stops_red = std.StringHashMap(void).init(a);
            for (itemsOf(t, "claims")) |c| {
                const parts = c.items();
                if (parts.len < 3) continue;
                const key = try std.fmt.allocPrint(a, "{s}: {s}", .{ parts[0].str_(), parts[1].str_() });
                const st = parts[2].str_();
                if (acc.states.get(key)) |was| {
                    if (!std.mem.eql(u8, was, st)) try acc.unsteady.put(key, {});
                } else try acc.states.put(key, st);
                if (isRed(st)) {
                    red = true;
                    try stops_red.put(parts[0].str_(), {});
                }
            }
            if (red) {
                acc.red_runs += 1;
                acc.last_red = at;
            }
            var sit = stops_red.keyIterator();
            while (sit.next()) |s| {
                const g2 = try acc.red_stops.getOrPut(s.*);
                if (!g2.found_existing) g2.value_ptr.* = 0;
                g2.value_ptr.* += 1;
            }
        }
    }
    var out: std.ArrayList(History) = .empty;
    for (order.items) |file| {
        const acc = by.get(file).?;
        var un: std.ArrayList([]const u8) = .empty;
        var uit = acc.unsteady.keyIterator();
        while (uit.next()) |k| try un.append(a, k.*);
        std.mem.sort([]const u8, un.items, {}, struct {
            fn lt(_: void, x: []const u8, y: []const u8) bool {
                return std.mem.lessThan(u8, x, y);
            }
        }.lt);
        var fr: std.ArrayList([]const u8) = .empty;
        var rit = acc.red_stops.iterator();
        while (rit.next()) |e| {
            if (e.value_ptr.* >= 2) try fr.append(a, e.key_ptr.*);
        }
        std.mem.sort([]const u8, fr.items, {}, struct {
            fn lt(_: void, x: []const u8, y: []const u8) bool {
                return std.mem.lessThan(u8, x, y);
            }
        }.lt);
        try out.append(a, .{ .file = file, .runs = acc.runs, .red_runs = acc.red_runs, .last_red = acc.last_red, .unsteady = un.items, .fragile = fr.items, .risk = 2 * acc.red_runs + un.items.len });
    }
    std.mem.sort(History, out.items, {}, struct {
        fn lt(_: void, x: History, y: History) bool {
            if (x.risk != y.risk) return x.risk > y.risk;
            return std.mem.lessThan(u8, x.file, y.file);
        }
    }.lt);
    return out.items;
}

pub fn historiesJson(a: Allocator, hs: []const History, store: []const u8) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"incidents\",\"protocol\":3,\"proposes\":\"only: the order is the one to walk first, not a verdict\",\"store\":");
    try b.js(store);
    try b.s(",\"tours\":[");
    for (hs, 0..) |h, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"file\":");
        try b.js(h.file);
        try b.s(",\"runs\":");
        try b.int(@intCast(h.runs));
        try b.s(",\"red_runs\":");
        try b.int(@intCast(h.red_runs));
        try b.s(",\"last_red\":");
        try b.js(h.last_red);
        try b.s(",\"risk\":");
        try b.int(@intCast(h.risk));
        try b.s(",\"unsteady\":[");
        for (h.unsteady, 0..) |u, i| {
            if (i > 0) try b.c(',');
            try b.js(u);
        }
        try b.s("],\"fragile\":[");
        for (h.fragile, 0..) |f, i| {
            if (i > 0) try b.c(',');
            try b.js(f);
        }
        try b.s("]}");
    }
    try b.s("]}\n");
    return b.done();
}

// ── the coverage map ─────────────────────────────────────────

pub const Cell = struct { file: []const u8, owned: usize, run: usize, state: []const u8 };

fn rankOf(state: []const u8) u8 {
    const order = [_][]const u8{ "kept", "unperceived", "unjudged", "unreached", "diverged" };
    for (order, 0..) |o, k| {
        if (std.mem.eql(u8, o, state)) return @intCast(k + 1);
    }
    return 0;
}

/// each file of the graph: its functions, how many a tour ran, and the worst state of the tours that ran one
pub fn cells(a: Allocator, log: J.Value, g: G.Graph) ![]const Cell {
    var worst = std.StringHashMap([]const u8).init(a);
    var ran = std.StringHashMap(void).init(a);
    for (itemsOf(log, "tours")) |t| {
        const st = strOf(t, "state");
        for (itemsOf(t, "nodes")) |n| {
            if (!std.mem.eql(u8, strOf(n, "evidence"), "observed")) continue;
            const at = g.indexOf(strOf(n, "id")) orelse continue;
            const node = g.nodes[at];
            try ran.put(node.id, {});
            const gop = try worst.getOrPut(node.file);
            if (!gop.found_existing or rankOf(st) > rankOf(gop.value_ptr.*)) gop.value_ptr.* = st;
        }
    }
    var owned = std.StringHashMap([2]usize).init(a);
    var files: std.ArrayList([]const u8) = .empty;
    for (g.nodes) |n| {
        if (G.isTop(n) or n.file.len == 0) continue;
        const gop = try owned.getOrPut(n.file);
        if (!gop.found_existing) {
            gop.value_ptr.* = .{ 0, 0 };
            try files.append(a, n.file);
        }
        gop.value_ptr.*[0] += 1;
        if (ran.contains(n.id)) gop.value_ptr.*[1] += 1;
    }
    std.mem.sort([]const u8, files.items, {}, struct {
        fn lt(_: void, x: []const u8, y: []const u8) bool {
            return std.mem.lessThan(u8, x, y);
        }
    }.lt);
    var out: std.ArrayList(Cell) = .empty;
    for (files.items) |f| {
        const c = owned.get(f).?;
        try out.append(a, .{ .file = f, .owned = c[0], .run = c[1], .state = worst.get(f) orelse "" });
    }
    return out.items;
}

fn colourOf(state: []const u8) []const u8 {
    if (std.mem.eql(u8, state, "kept")) return "#2e9e5b";
    if (std.mem.eql(u8, state, "diverged")) return "#d64545";
    if (std.mem.eql(u8, state, "unreached")) return "#e8912d";
    if (std.mem.eql(u8, state, "unjudged")) return "#8a8f98";
    if (std.mem.eql(u8, state, "unperceived")) return "#4a7fd4";
    return "#ffffff";
}

/// the map as SVG: a cell a file, in the order of their paths, coloured by state and shaded by the share of its
/// functions a tour ran; each cell's title names the file and its figures
pub fn mapSvg(a: Allocator, cs: []const Cell, title: []const u8) ![]u8 {
    const cols: usize = 40;
    const size: usize = 18;
    const rows = (cs.len + cols - 1) / cols;
    const w = cols * size + 20;
    const h = rows * size + 70;
    var b = T.Buf.init(a);
    try b.s(try std.fmt.allocPrint(a, "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{d}\" height=\"{d}\" viewBox=\"0 0 {d} {d}\" font-family=\"sans-serif\">\n", .{ w, h, w, h }));
    try b.s(try std.fmt.allocPrint(a, "<rect width=\"{d}\" height=\"{d}\" fill=\"#fafafa\"/>\n<text x=\"10\" y=\"18\" font-size=\"13\">", .{ w, h }));
    try b.s(try xmlText(a, title));
    try b.s("</text>\n");
    const legend = [_][]const u8{ "kept", "diverged", "unreached", "unjudged", "unperceived", "" };
    for (legend, 0..) |l, k| {
        const x = 10 + k * 110;
        try b.s(try std.fmt.allocPrint(a, "<rect x=\"{d}\" y=\"28\" width=\"12\" height=\"12\" fill=\"{s}\" stroke=\"#555\"/><text x=\"{d}\" y=\"39\" font-size=\"11\">{s}</text>\n", .{ x, colourOf(l), x + 16, if (l.len == 0) "no tour ran it" else l }));
    }
    for (cs, 0..) |c, k| {
        const x = 10 + (k % cols) * size;
        const y = 50 + (k / cols) * size;
        const share: f64 = if (c.owned == 0) 0 else @as(f64, @floatFromInt(c.run)) / @as(f64, @floatFromInt(c.owned));
        const opacity: f64 = if (c.state.len == 0) 1 else 0.35 + 0.65 * share;
        try b.s(try std.fmt.allocPrint(a, "<rect x=\"{d}\" y=\"{d}\" width=\"{d}\" height=\"{d}\" fill=\"{s}\" fill-opacity=\"{d:.2}\" stroke=\"#bbb\"><title>", .{ x, y, size - 2, size - 2, colourOf(c.state), opacity }));
        try b.s(try xmlText(a, try std.fmt.allocPrint(a, "{s}: {d} of {d} functions run, {s}", .{ c.file, c.run, c.owned, if (c.state.len == 0) "no tour ran one" else c.state })));
        try b.s("</title></rect>\n");
    }
    try b.s("</svg>\n");
    return b.done();
}

fn xmlText(a: Allocator, s: []const u8) ![]const u8 {
    var b = T.Buf.init(a);
    for (s) |ch| switch (ch) {
        '<' => try b.s("&lt;"),
        '>' => try b.s("&gt;"),
        '&' => try b.s("&amp;"),
        '"' => try b.s("&quot;"),
        else => try b.c(ch),
    };
    return b.done();
}

// ── tests ────────────────────────────────────────────────────

const sample_graph =
    \\{"testoor":"graph","protocol":2,"subject":"s","fold":"ascii","nodes":[
    \\{"id":"Net","name":"Net","file":"p.haro","line":4},{"id":"Gross","name":"Gross","file":"p.haro","line":8},
    \\{"id":"Other","name":"Other","file":"q.haro","line":1}],
    \\"edges":[{"from":"Gross","to":"Net"},{"from":"Other","to":"Net"},{"from":"Other","to":"Gross"}]}
;
const sample_log =
    \\{"root":"t","seed":7,"tours":[{"file":"t/a_narrated.haro","state":"diverged","end":"finished","seed":7,
    \\"stops":[{"title":"price","claims":[{"claim":"gross is net plus vat","line":4,"state":"diverged"},{"claim":"x","line":5,"state":"kept"}]}],
    \\"nodes":[{"id":"Net","evidence":"observed"},{"id":"Gross","evidence":"observed"},{"id":"Other","evidence":"mentioned"}]},
    \\{"file":"t/b_narrated.haro","state":"kept","end":"finished","seed":7,"stops":[{"title":"ok","claims":[{"claim":"y","line":2,"state":"kept"}]}],
    \\"nodes":[{"id":"Net","evidence":"observed"}]}]}
;

const Fake = struct {
    fn source(_: *const anyopaque, _: Allocator, file: []const u8) ?[]const u8 {
        if (std.mem.eql(u8, file, "t/a_narrated.haro")) return "Then(\"gross is net plus vat\", Gross(100), 120)\n? Net(1)\n? Other()\n";
        if (std.mem.eql(u8, file, "p.haro")) return "# Net of an amount.\n#\n#   returns a number\nfunc Net(nX)\n\treturn nX\nend\n# Gross is the net plus the vat.\nfunc Gross(nX)\n";
        return null;
    }
    fn history(_: *const anyopaque, a: Allocator, file: []const u8) ?[]const u8 {
        return std.fmt.allocPrint(a, "abc1234 2026-11-29 a change to {s}", .{file}) catch null;
    }
};

test "a red stop explained: its replay, and the functions it names and ran, fewest callers first, with their promise" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const g = try G.fromValue(a, try J.parse(a, sample_graph));
    const dummy: u8 = 0;
    const look = Lookup{ .ctx = @ptrCast(&dummy), .source = Fake.source, .history = Fake.history };
    const ex = try explain(a, try J.parse(a, sample_log), g, look, 10);
    try testing.expectEqual(@as(usize, 1), ex.len);
    try testing.expectEqualStrings("testoor walk t --suffix a_narrated.haro --seed 7", ex[0].replay);
    try testing.expectEqual(@as(usize, 1), ex[0].red.len);
    try testing.expectEqual(@as(usize, 2), ex[0].suspects.len);
    try testing.expectEqualStrings("Gross", ex[0].suspects[0].id); // one caller
    try testing.expectEqualStrings("Net", ex[0].suspects[1].id); // two callers
    try testing.expectEqualStrings("Gross is the net plus the vat.", ex[0].suspects[0].promise);
    try testing.expectEqualStrings("Net of an amount.", ex[0].suspects[1].promise);
    try testing.expectEqualStrings("abc1234 2026-11-29 a change to p.haro", ex[0].suspects[0].last_change);
    try testing.expectEqual(@as(usize, 1), ex[0].named_not_run); // Other: named, never run
    const j = try explainJson(a, ex, "log.json");
    try testing.expect(std.mem.indexOf(u8, j, "\"proposes\":\"only: nothing here changes a verdict") != null);
}

test "incident memory: red runs, unsteady claims, fragile stops, and the tours in the order of their risk" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const r1 = try J.parse(a, "{\"seed\":1,\"tours\":[{\"file\":\"a\",\"state\":\"diverged\",\"end\":\"finished\",\"stops\":[{\"title\":\"s\",\"claims\":[{\"claim\":\"c\",\"state\":\"diverged\"}]}]},{\"file\":\"b\",\"state\":\"kept\",\"end\":\"finished\",\"stops\":[{\"title\":\"t\",\"claims\":[{\"claim\":\"d\",\"state\":\"kept\"}]}]}]}");
    const r2 = try J.parse(a, "{\"seed\":2,\"tours\":[{\"file\":\"a\",\"state\":\"diverged\",\"end\":\"finished\",\"stops\":[{\"title\":\"s\",\"claims\":[{\"claim\":\"c\",\"state\":\"diverged\"}]}]},{\"file\":\"b\",\"state\":\"diverged\",\"end\":\"finished\",\"stops\":[{\"title\":\"t\",\"claims\":[{\"claim\":\"d\",\"state\":\"diverged\"}]}]}]}");
    const r3 = try J.parse(a, "{\"seed\":3,\"tours\":[{\"file\":\"a\",\"state\":\"kept\",\"end\":\"finished\",\"stops\":[{\"title\":\"s\",\"claims\":[{\"claim\":\"c\",\"state\":\"kept\"}]}]}]}");
    const store = try std.mem.concat(a, u8, &.{ try incidentLine(a, r1, "1.json", "2026-11-27"), try incidentLine(a, r2, "2.json", "2026-11-28"), try incidentLine(a, r3, "3.json", "2026-11-29") });
    const hs = try histories(a, store);
    try testing.expectEqual(@as(usize, 2), hs.len);
    try testing.expectEqualStrings("a", hs[0].file);
    try testing.expectEqual(@as(usize, 3), hs[0].runs);
    try testing.expectEqual(@as(usize, 2), hs[0].red_runs);
    try testing.expectEqualStrings("2026-11-28", hs[0].last_red);
    try testing.expectEqual(@as(usize, 1), hs[0].unsteady.len);
    try testing.expectEqual(@as(usize, 1), hs[0].fragile.len);
    try testing.expectEqual(@as(usize, 5), hs[0].risk);
    try testing.expectEqualStrings("b", hs[1].file);
    try testing.expectEqual(@as(usize, 0), hs[1].fragile.len);
}

test "the coverage map: a cell a file, coloured by the worst state of the tours that ran it" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const g = try G.fromValue(a, try J.parse(a, sample_graph));
    const cs = try cells(a, try J.parse(a, sample_log), g);
    try testing.expectEqual(@as(usize, 2), cs.len);
    try testing.expectEqualStrings("p.haro", cs[0].file);
    try testing.expectEqual(@as(usize, 2), cs[0].owned);
    try testing.expectEqual(@as(usize, 2), cs[0].run);
    try testing.expectEqualStrings("diverged", cs[0].state);
    try testing.expectEqualStrings("", cs[1].state);
    const svg = try mapSvg(a, cs, "map <of> s");
    try testing.expect(std.mem.indexOf(u8, svg, "<title>p.haro: 2 of 2 functions run, diverged</title>") != null);
    try testing.expect(std.mem.indexOf(u8, svg, "map &lt;of&gt; s") != null);
}
