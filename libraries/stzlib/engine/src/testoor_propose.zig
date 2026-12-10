//! P7, proposals a person confirms (roadmap P7; TESTOOR_PROTOCOL_3.md 6.16): a promise written in words bound to graph
//! nodes, and a tour drafted for a node no tour walks.
//!
//! SENTENCES TO NODES. A designer writes a promise in words; the graph's functions whose names share its words are
//! PROPOSED, each with the words it shares, the most shared first. A word is compared without case, a name split at its
//! capitals and underscores, a final `s` dropped, and the words that carry no meaning left out. This is a lexical match:
//! it proposes, and only a person's confirmation (`--confirm ID --by NAME`) records a binding, one line of a store.
//!
//! A DRAFT. For a node no tour walks, six lines a person finishes: the load of the subject, a stop, the promise its doc
//! comment makes, a call (on a fresh object of its class's domain for a method that takes nothing), the answer printed,
//! and the line where the person writes the claim. The draft is read by the reader like any tour and walked once to show
//! the answer; it holds no claim, so it is unjudged until a person writes one, and it is written where `--out` says,
//! never into a suite.
//!
//! Pure Zig: it links no language runtime.

const std = @import("std");
const Allocator = std.mem.Allocator;
const testing = std.testing;
const T = @import("testoor_text.zig");
const G = @import("testoor_graph.zig");
const X = @import("testoor_excursion.zig");
const Xp = @import("testoor_explain.zig");

const stop_words = [_][]const u8{ "a", "an", "the", "of", "to", "is", "are", "be", "and", "or", "in", "on", "for", "it", "its", "it's", "by", "as", "at", "that", "this", "with", "from", "never", "always", "every", "each", "any", "no", "not", "one", "when", "than", "what", "which", "who", "whose" };

fn stem(a: Allocator, w: []const u8) ![]const u8 {
    const l = try T.lowerAscii(a, w);
    if (l.len > 3 and l[l.len - 1] == 's' and l[l.len - 2] != 's') return l[0 .. l.len - 1];
    return l;
}

/// the words of a sentence that carry meaning, lower case, a final s dropped, each once
pub fn wordsOf(a: Allocator, sentence: []const u8) ![]const []const u8 {
    var out: std.ArrayList([]const u8) = .empty;
    var i: usize = 0;
    while (i < sentence.len) {
        while (i < sentence.len and !std.ascii.isAlphanumeric(sentence[i])) : (i += 1) {}
        const from = i;
        while (i < sentence.len and std.ascii.isAlphanumeric(sentence[i])) : (i += 1) {}
        if (i == from) continue;
        const w = try stem(a, sentence[from..i]);
        var skip = false;
        for (stop_words) |s| {
            if (std.mem.eql(u8, s, w)) skip = true;
        }
        for (out.items) |o| {
            if (std.mem.eql(u8, o, w)) skip = true;
        }
        if (!skip) try out.append(a, w);
    }
    return out.items;
}

/// a name's words: split at its capitals, digits and underscores, lower case, a final s dropped
pub fn partsOf(a: Allocator, name: []const u8) ![]const []const u8 {
    var out: std.ArrayList([]const u8) = .empty;
    var from: usize = 0;
    var i: usize = 0;
    while (i <= name.len) : (i += 1) {
        const end = i == name.len or name[i] == '_' or name[i] == '@' or (i > from and std.ascii.isUpper(name[i]) and !std.ascii.isUpper(name[i - 1]));
        if (end) {
            if (i > from) try out.append(a, try stem(a, name[from..i]));
            from = if (i < name.len and (name[i] == '_' or name[i] == '@')) i + 1 else i;
        }
    }
    return out.items;
}

pub const Proposal = struct { id: []const u8, file: []const u8, line: i64, shared: []const []const u8 };

/// the nodes whose name shares words with the sentence, the most shared first, then the shortest name, then the id
pub fn propose(a: Allocator, g: G.Graph, sentence: []const u8, top: usize) ![]const Proposal {
    const ws = try wordsOf(a, sentence);
    var out: std.ArrayList(Proposal) = .empty;
    for (g.nodes) |n| {
        if (G.isTop(n)) continue;
        const short = if (std.mem.lastIndexOfScalar(u8, n.id, '.')) |d| n.id[d + 1 ..] else n.id;
        const parts = try partsOf(a, short);
        var shared: std.ArrayList([]const u8) = .empty;
        for (ws) |w| {
            for (parts) |p| {
                if (std.mem.eql(u8, w, p)) {
                    try shared.append(a, w);
                    break;
                }
            }
        }
        if (shared.items.len > 0) try out.append(a, .{ .id = n.id, .file = n.file, .line = n.line, .shared = shared.items });
    }
    std.mem.sort(Proposal, out.items, {}, struct {
        fn lt(_: void, x: Proposal, y: Proposal) bool {
            if (x.shared.len != y.shared.len) return x.shared.len > y.shared.len;
            if (x.id.len != y.id.len) return x.id.len < y.id.len;
            return std.ascii.lessThanIgnoreCase(x.id, y.id);
        }
    }.lt);
    return out.items[0..@min(top, out.items.len)];
}

pub fn proposalsJson(a: Allocator, sentence: []const u8, ps: []const Proposal) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"binding-proposal\",\"protocol\":3,\"proposes\":\"only: a person confirms a binding with --confirm and --by\",\"sentence\":");
    try b.js(sentence);
    try b.s(",\"proposals\":[");
    for (ps, 0..) |p, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"id\":");
        try b.js(p.id);
        try b.s(",\"file\":");
        try b.js(p.file);
        try b.s(",\"line\":");
        try b.int(p.line);
        try b.s(",\"shared\":[");
        for (p.shared, 0..) |w, i| {
            if (i > 0) try b.c(',');
            try b.js(w);
        }
        try b.s("]}");
    }
    try b.s("]}\n");
    return b.done();
}

/// a confirmed binding, one line of the store
pub fn bindingLine(a: Allocator, sentence: []const u8, id: []const u8, by: []const u8, at: []const u8) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"sentence\":");
    try b.js(sentence);
    try b.s(",\"node\":");
    try b.js(id);
    try b.s(",\"by\":");
    try b.js(by);
    try b.s(",\"at\":");
    try b.js(at);
    try b.s("}\n");
    return b.done();
}

/// six lines for a node, the claim left to a person
pub fn draft(a: Allocator, g: G.Graph, id: []const u8, source: ?[]const u8, arity: ?i64, entry: []const u8, given: []const X.Given) ![]u8 {
    const at = g.indexOf(id) orelse return error.NoSuchNode;
    const n = g.nodes[at];
    const dot = std.mem.lastIndexOfScalar(u8, n.id, '.');
    const name = if (dot) |d| n.id[d + 1 ..] else n.id;
    const promise = if (source) |s| try Xp.promiseAbove(a, s, n.line) else "";
    var call: []const u8 = undefined;
    if (arity != null and arity.? == 0) {
        if (dot) |d| {
            const cls = n.id[0..d];
            if (X.domainOf(cls, given)) |dm| {
                call = try std.fmt.allocPrint(a, "xGot = (new {s}({s})).{s}()", .{ cls, dm.samples[0], name });
            } else {
                call = try std.fmt.allocPrint(a, "xGot = (new {s}).{s}()   # name the object to build: its class has no domain", .{ cls, name });
            }
        } else call = try std.fmt.allocPrint(a, "xGot = {s}()", .{name});
    } else {
        call = try std.fmt.allocPrint(a, "xGot = {s}()   # it takes {s} parameter(s): name its inputs", .{ name, if (arity) |x| try std.fmt.allocPrint(a, "{d}", .{x}) else "some" });
    }
    // a program that loads a `.haro` file is drafted in plain Haro: `print`, and `String()` for the answer
    const plain = std.mem.endsWith(u8, entry, ".haro");
    var b = T.Buf.init(a);
    try b.s(try std.fmt.allocPrint(a, "load \"{s}\"\n", .{entry}));
    try b.s(try std.fmt.allocPrint(a, "{s} \"[testoor stop {s}]\"\n", .{ if (plain) "print" else "?", n.id }));
    try b.s(try std.fmt.allocPrint(a, "# what it promises: {s}\n", .{if (promise.len > 0) promise else "its documentation says nothing; write what it should answer"}));
    try b.s(call);
    try b.c('\n');
    try b.s(if (plain) "print \"  answered: \" + String(xGot)\n" else "? \"  answered: \" + @@(xGot)\n");
    try b.s(try std.fmt.allocPrint(a, "# the claim is the person's: compare xGot with the promise, then print \"[testoor ok ...]\" or \"[testoor fail ...]\" -- drafted by testoor draft from {s}:{d}\n", .{ n.file, n.line }));
    return b.done();
}

test "the words of a sentence and of a name, and the nodes that share them" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const J = @import("testoor_json.zig");
    const ws = try wordsOf(a, "The vat never exceeds a quarter of the net amounts");
    try testing.expectEqual(@as(usize, 5), ws.len);
    try testing.expectEqualStrings("vat", ws[0]);
    try testing.expectEqualStrings("exceed", ws[1]);
    try testing.expectEqualStrings("amount", ws[4]);
    const ps = try partsOf(a, "VatOfNetAmount");
    try testing.expectEqual(@as(usize, 4), ps.len);
    try testing.expectEqualStrings("of", ps[1]);
    const ps2 = try partsOf(a, "@ROT13_Encode");
    try testing.expectEqualStrings("rot13", ps2[0]);
    try testing.expectEqualStrings("encode", ps2[1]);
    const g = try G.fromValue(a, try J.parse(a,
        \\{"testoor":"graph","protocol":2,"subject":"p","fold":"ascii","nodes":[
        \\{"id":"VatOf","name":"VatOf","file":"p.haro","line":1},{"id":"NetAmountOf","name":"NetAmountOf","file":"p.haro","line":4},
        \\{"id":"Price.VatOfNet","name":"VatOfNet","kind":"method","file":"p.haro","line":8},{"id":"Label","name":"Label","file":"p.haro","line":12}],"edges":[]}
    ));
    const pr = try propose(a, g, "the vat never exceeds a quarter of the net", 5);
    try testing.expectEqual(@as(usize, 3), pr.len);
    try testing.expectEqualStrings("Price.VatOfNet", pr[0].id); // vat and net
    try testing.expectEqualStrings("VatOf", pr[1].id); // vat, the shorter name
    const line = try bindingLine(a, "the vat is a fifth", "VatOf", "the Principal", "2026-11-29");
    try testing.expectEqualStrings("{\"sentence\":\"the vat is a fifth\",\"node\":\"VatOf\",\"by\":\"the Principal\",\"at\":\"2026-11-29\"}\n", line);
    const d = try draft(a, g, "Label", "# The label of the price.\nfunc Label\n", 0, "../../stzBase.ring", &.{});
    // Label's line is 12 in the graph: no doc block there in this source, so the draft asks for one
    try testing.expect(std.mem.indexOf(u8, d, "load \"../../stzBase.ring\"\n? \"[testoor stop Label]\"\n") == 0);
    try testing.expect(std.mem.indexOf(u8, d, "xGot = Label()\n") != null);
    try testing.expectError(error.NoSuchNode, draft(a, g, "Nope", null, 0, "x", &.{}));
    // a program that loads a `.haro` file is drafted in plain Haro
    const h = try draft(a, g, "Label", null, 0, "p.haro", &.{});
    try testing.expect(std.mem.indexOf(u8, h, "load \"p.haro\"\nprint \"[testoor stop Label]\"\n") == 0);
    try testing.expect(std.mem.indexOf(u8, h, "print \"  answered: \" + String(xGot)\n") != null);
}
