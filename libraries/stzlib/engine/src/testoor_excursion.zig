//! TR5 excursions (roadmap P5; TESTOOR_PROTOCOL_3.md 6.12): the `Verb` / `Verbed` / `VerbQ` triples a graph holds, each a
//! metamorphic relation, and the tour that walks them.
//!
//! A class of the library offers one operation three ways: `Sort` changes the object in place, `Sorted` answers the
//! changed value and leaves the object as it was, and `SortQ` changes it and answers the object, so a call can be chained.
//! Three ways of one operation must agree, and their agreement needs no expected value written by hand -- the relation is
//! the oracle. For each input of the class's domain the tour claims:
//!
//!   - **Verb in place leaves the object holding what Verbed answers;**
//!   - **Verbed leaves its object as it was** (a fresh object from the same input is what "as it was" means, so whatever
//!     the constructor does to its input is not counted against the method);
//!   - **VerbQ answers the object Verb leaves.**
//!
//! A raise is a claim of its own, built at run time, so it is counted only when it happens (6.2).
//!
//! WHICH TRIPLES. A method `Verb` of a class whose class also has `VerbQ` and a past form: `Verb` + `ed`, + `d`, the last
//! consonant doubled + `ed` (`Trimmed`), or `y` turned to `ied` (`Copied`); names are compared without case, as the
//! languages do. The three must be defined in the same class. Walked are the triples that take no parameter, are not of
//! chance (a name holding `random` or `shuffle`: its answer changes from call to call, so no two ways can agree) and whose
//! class has a domain of inputs. Every other triple is in the record with its reason. The parameters are read at each
//! method's definition line, from the source, since the graph does not carry them.
//!
//! THE DOMAINS. Built in, by the class's name: texts in several scripts for `stzString` and its family, lists for
//! `stzList` and the list tools, lists of lists, of pairs, of numbers and of texts for those classes (`stzStringList`
//! too), single characters for `stzStringChar` and `stzChar`, and numbers for `stzNumber`. The lists of lists, of pairs and of numbers hold no empty list: those classes'
//! constructors refuse one, which is theirs to refuse and no triple's. `--domain CLASS=NAME` gives a class one of them.
//!
//! Pure Zig: it links no language runtime. The graph is testoor_graph.zig's, the reader testoor_mutant.zig's.

const std = @import("std");
const Allocator = std.mem.Allocator;
const testing = std.testing;
const G = @import("testoor_graph.zig");
const T = @import("testoor_text.zig");
const M = @import("testoor_mutant.zig");

// ── the domains ──────────────────────────────────────────────

/// a domain of inputs: each sample is a literal of the tour's language, written into the tour as it stands
pub const Domain = struct { name: []const u8, samples: []const []const u8 };

pub const domains = [_]Domain{
    .{ .name = "texts", .samples = &.{ "\"hello world\"", "\"\"", "\"Ünïcödé ÇA va\"", "\"مرحبا بالعالم\"", "\"שלום עולם\"", "\"😀 a 😀 b\"", "\"  padded  \"", "\"MiXeD 123 ß\"" } },
    .{ .name = "lists", .samples = &.{ "[]", "[1, 2, 3]", "[3, 1, 2]", "[\"b\", \"a\", \"c\"]", "[1, \"a\", 2]", "[5, 5, 1, 5]", "[[1, 2], [3]]" } },
    .{ .name = "lists of lists", .samples = &.{ "[[1, 2], [3, 4]]", "[[3, 1], [2]]", "[[\"b\", \"a\"], [\"c\"]]", "[[1], [2, 3], [4, 5, 6]]", "[[5, 5], [5]]" } },
    .{ .name = "lists of pairs", .samples = &.{ "[[1, 2], [3, 4]]", "[[\"a\", 1], [\"b\", 2]]", "[[2, 1], [1, 2]]" } },
    .{ .name = "lists of numbers", .samples = &.{ "[1, 2, 3]", "[3, 1, 2]", "[-1, 0, 1]", "[2.5, 1.5]", "[7]", "[5, 5, 1]" } },
    .{ .name = "lists of texts", .samples = &.{ "[]", "[\"b\", \"a\", \"c\"]", "[\"\", \"x\"]", "[\"مرحبا\", \"hello\"]", "[\"a\", \"a\"]" } },
    .{ .name = "numbers", .samples = &.{ "12", "0", "-3", "2.5" } },
    .{ .name = "chars", .samples = &.{ "\"a\"", "\"Z\"", "\"5\"", "\"é\"", "\"ש\"", "\"😀\"", "\" \"", "\"€\"" } },
};

pub fn domainNamed(name: []const u8) ?Domain {
    for (domains) |d| {
        if (std.ascii.eqlIgnoreCase(d.name, name)) return d;
    }
    return null;
}

/// a class given a domain by `--domain CLASS=NAME`
pub const Given = struct { class: []const u8, domain: []const u8 };

/// the domain of a class: one it was given, else the built-in one its name names, else none
pub fn domainOf(class: []const u8, given: []const Given) ?Domain {
    for (given) |gv| {
        if (std.ascii.eqlIgnoreCase(gv.class, class)) return domainNamed(gv.domain);
    }
    const Pick = struct { prefix: []const u8, exact: bool, domain: []const u8 };
    const picks = [_]Pick{
        .{ .prefix = "stzlistoflists", .exact = true, .domain = "lists of lists" },
        .{ .prefix = "stzlistofpairs", .exact = true, .domain = "lists of pairs" },
        .{ .prefix = "stzlistofnumbers", .exact = true, .domain = "lists of numbers" },
        .{ .prefix = "stzlistofstrings", .exact = true, .domain = "lists of texts" },
        .{ .prefix = "stzstringlist", .exact = true, .domain = "lists of texts" },
        .{ .prefix = "stzlist", .exact = true, .domain = "lists" },
        .{ .prefix = "stzlistflattener", .exact = true, .domain = "lists" },
        .{ .prefix = "stzlistmerger", .exact = true, .domain = "lists" },
        .{ .prefix = "stzlisttrimmer", .exact = true, .domain = "lists" },
        .{ .prefix = "stzlistmover", .exact = true, .domain = "lists" },
        .{ .prefix = "stzlistsorter", .exact = true, .domain = "lists" },
        .{ .prefix = "stzlistclassifier", .exact = true, .domain = "lists" },
        .{ .prefix = "stznumber", .exact = true, .domain = "numbers" },
        .{ .prefix = "stzstringchar", .exact = true, .domain = "chars" },
        .{ .prefix = "stzchar", .exact = true, .domain = "chars" },
        .{ .prefix = "stzstring", .exact = false, .domain = "texts" },
    };
    for (picks) |p| {
        const hit = if (p.exact) std.ascii.eqlIgnoreCase(class, p.prefix) else std.ascii.startsWithIgnoreCase(class, p.prefix);
        if (hit) return domainNamed(p.domain);
    }
    return null;
}

// ── the triples ──────────────────────────────────────────────

/// the past forms a verb may take, lower case: + ed, + d, the last consonant doubled + ed, y -> ied
pub fn pastForms(a: Allocator, verb_lower: []const u8) ![]const []const u8 {
    var out: std.ArrayList([]const u8) = .empty;
    const v = verb_lower;
    try out.append(a, try std.fmt.allocPrint(a, "{s}ed", .{v}));
    try out.append(a, try std.fmt.allocPrint(a, "{s}d", .{v}));
    if (v.len > 2) {
        const last = v[v.len - 1];
        const isVowel = struct {
            fn f(ch: u8) bool {
                return std.mem.indexOfScalar(u8, "aeiou", ch) != null;
            }
        }.f;
        if (!isVowel(last) and std.mem.indexOfScalar(u8, "wxy", last) == null and isVowel(v[v.len - 2]) and !isVowel(v[v.len - 3]))
            try out.append(a, try std.fmt.allocPrint(a, "{s}{c}ed", .{ v, last }));
    }
    if (v.len > 1 and v[v.len - 1] == 'y') try out.append(a, try std.fmt.allocPrint(a, "{s}ied", .{v[0 .. v.len - 1]}));
    return out.items;
}

/// an operation whose answer changes from call to call: no two ways of it can agree
pub fn ofChance(name: []const u8) bool {
    return std.ascii.indexOfIgnoreCase(name, "random") != null or std.ascii.indexOfIgnoreCase(name, "shuffle") != null;
}

/// the number of parameters a definition line declares (`def Name`, `def Name()`, `func Name(a, b)`), or null when the
/// line is no definition
pub fn arityOf(line: []const u8) ?i64 {
    const t = std.mem.trim(u8, line, " \t\r");
    var rest: []const u8 = undefined;
    if (std.ascii.startsWithIgnoreCase(t, "def ")) {
        rest = t[4..];
    } else if (std.ascii.startsWithIgnoreCase(t, "func ")) {
        rest = t[5..];
    } else return null;
    rest = std.mem.trimLeft(u8, rest, " \t");
    var k: usize = 0;
    while (k < rest.len and (std.ascii.isAlphanumeric(rest[k]) or rest[k] == '_' or rest[k] == '@')) : (k += 1) {}
    if (k == 0) return null;
    const after = std.mem.trimLeft(u8, rest[k..], " \t");
    if (after.len == 0 or after[0] != '(') return 0;
    const close = std.mem.indexOfScalar(u8, after, ')') orelse return null;
    const inner = std.mem.trim(u8, after[1..close], " \t");
    if (inner.len == 0) return 0;
    return @intCast(std.mem.count(u8, inner, ",") + 1);
}

pub const Triple = struct {
    class: []const u8,
    verb: []const u8,
    verbed: []const u8,
    verbq: []const u8,
    file: []const u8,
    lines: [3]i64,
    arity: [3]?i64,
    domain: []const u8 = "",
    inputs: usize = 0,
    walked: bool = false,
    why: []const u8 = "",
};

pub const Found = struct {
    subject: []const u8,
    triples: []const Triple,
    /// the classes that hold a triple
    classes: usize,
    walked: usize,
    /// of the triples not walked, by reason
    with_parameters: usize = 0,
    of_chance: usize = 0,
    no_domain: usize = 0,
    unread: usize = 0,
};

const Meth = struct { name: []const u8, node: G.Node };

fn lessIgnoreCase(_: void, x: []const u8, y: []const u8) bool {
    return std.ascii.lessThanIgnoreCase(x, y);
}

/// The triples of the graph's classes (only `only` when it names any), in the order of their class and verb.
pub fn find(a: Allocator, g: G.Graph, reader: M.Reader, only: []const []const u8, given: []const Given) !Found {
    return findFrom(a, g, reader, only, given, "");
}

/// As `find`; with `input` named, every triple that takes no parameter and is not of chance is walked on that one input,
/// which `testoor property` gives each run (`--input NAME`, TESTOOR_PROTOCOL_3.md 6.12), whatever its class's domain.
pub fn findFrom(a: Allocator, g: G.Graph, reader: M.Reader, only: []const []const u8, given: []const Given, input: []const u8) !Found {
    // each class's methods, by their name in lower case
    var classes = std.StringHashMap(std.StringHashMap(Meth)).init(a);
    var class_names = std.StringHashMap([]const u8).init(a);
    for (g.nodes) |n| {
        if (!std.ascii.eqlIgnoreCase(n.kind, "method")) continue;
        const dot = std.mem.lastIndexOfScalar(u8, n.id, '.') orelse continue;
        const cls = n.id[0..dot];
        const name = n.id[dot + 1 ..];
        if (only.len > 0) {
            var wanted = false;
            for (only) |o| {
                if (std.ascii.eqlIgnoreCase(o, cls)) wanted = true;
            }
            if (!wanted) continue;
        }
        const ck = try T.lowerAscii(a, cls);
        const gop = try classes.getOrPut(ck);
        if (!gop.found_existing) {
            gop.value_ptr.* = std.StringHashMap(Meth).init(a);
            try class_names.put(ck, cls);
        }
        const mk = try T.lowerAscii(a, name);
        if (!gop.value_ptr.contains(mk)) try gop.value_ptr.put(mk, .{ .name = name, .node = n });
    }
    var keys: std.ArrayList([]const u8) = .empty;
    var kit = classes.keyIterator();
    while (kit.next()) |k| try keys.append(a, k.*);
    std.mem.sort([]const u8, keys.items, {}, lessIgnoreCase);

    var lines_of = std.StringHashMap([]const []const u8).init(a);
    var out: std.ArrayList(Triple) = .empty;
    var f = Found{ .subject = g.subject, .triples = &.{}, .classes = 0, .walked = 0 };
    for (keys.items) |ck| {
        const ms = classes.get(ck).?;
        var names: std.ArrayList([]const u8) = .empty;
        var mit = ms.keyIterator();
        while (mit.next()) |k| try names.append(a, k.*);
        std.mem.sort([]const u8, names.items, {}, lessIgnoreCase);
        var held = false;
        for (names.items) |mk| {
            if (std.mem.endsWith(u8, mk, "q") or std.mem.endsWith(u8, mk, "ed")) continue;
            const q = ms.get(try std.fmt.allocPrint(a, "{s}q", .{mk})) orelse continue;
            var past: ?Meth = null;
            for (try pastForms(a, mk)) |pf| {
                if (ms.get(pf)) |p| {
                    past = p;
                    break;
                }
            }
            const p = past orelse continue;
            const v = ms.get(mk).?;
            var t = Triple{
                .class = class_names.get(ck).?,
                .verb = v.name,
                .verbed = p.name,
                .verbq = q.name,
                .file = v.node.file,
                .lines = .{ v.node.line, p.node.line, q.node.line },
                .arity = .{ null, null, null },
            };
            for ([_]G.Node{ v.node, p.node, q.node }, 0..) |n, k| {
                const ls = lines_of.get(n.file) orelse blk: {
                    const text = reader.read(reader.ctx, a, n.file) orelse break :blk &[_][]const u8{};
                    var split: std.ArrayList([]const u8) = .empty;
                    var it = std.mem.splitScalar(u8, text, '\n');
                    while (it.next()) |l| try split.append(a, l);
                    try lines_of.put(n.file, split.items);
                    break :blk split.items;
                };
                if (n.line >= 1 and n.line <= ls.len) t.arity[k] = arityOf(ls[@intCast(n.line - 1)]);
            }
            held = true;
            if (t.arity[0] == null or t.arity[1] == null or t.arity[2] == null) {
                t.why = "a definition line could not be read";
                f.unread += 1;
            } else if (t.arity[0].? != 0 or t.arity[1].? != 0 or t.arity[2].? != 0) {
                t.why = try std.fmt.allocPrint(a, "takes parameters: {d}, {d} and {d}", .{ t.arity[0].?, t.arity[1].?, t.arity[2].? });
                f.with_parameters += 1;
            } else if (ofChance(t.verb)) {
                t.why = "of chance: its answer changes from call to call";
                f.of_chance += 1;
            } else if (input.len > 0) {
                t.walked = true;
                t.domain = try std.fmt.allocPrint(a, "the input {s}", .{input});
                t.inputs = 1;
                f.walked += 1;
            } else if (domainOf(t.class, given)) |d| {
                t.walked = true;
                t.domain = d.name;
                t.inputs = d.samples.len;
                f.walked += 1;
            } else {
                t.why = "no domain of inputs for its class";
                f.no_domain += 1;
            }
            try out.append(a, t);
        }
        if (held) f.classes += 1;
    }
    f.triples = out.items;
    return f;
}

// ── the tour ─────────────────────────────────────────────────

/// The excursion tour: a stop for each triple walked, three claims for each input of its domain.
pub fn tourSource(a: Allocator, f: Found, loads: []const []const u8, given: []const Given) ![]u8 {
    return tourSourceWith(a, f, loads, given, .{});
}

/// How a tour is written: `show` names the function that writes a value as text for the claims to compare (the library's
/// `@@` unless named), and `input`, when named, makes the tour read its one input with `TestoorInput(input)` and walk every
/// triple on it, for `testoor property` to run once per input; such a tour closes no scenario and prints no summary, since
/// the property record counts its runs.
pub const TourOpts = struct { show: []const u8 = "@@", input: []const u8 = "" };

pub fn tourSourceWith(a: Allocator, f: Found, loads: []const []const u8, given: []const Given, o: TourOpts) ![]u8 {
    var b = T.Buf.init(a);
    for (loads) |l| {
        try b.s("load \"");
        try b.s(l);
        try b.s("\"\n");
    }
    try b.s("\n# Excursions written by `testoor excursions` from the graph of ");
    try b.s(if (f.subject.len > 0) f.subject else "the unit");
    try b.s(" (TESTOOR_PROTOCOL_3.md 6.12).\n");
    try b.s("# For each Verb / Verbed / VerbQ triple that takes no parameter, on each input of its class's domain:\n");
    try b.s("#   Verb in place leaves the object holding what Verbed answers;\n");
    try b.s("#   Verbed leaves its object as it was, which is what a fresh object of the same input holds;\n");
    try b.s("#   VerbQ answers the object Verb leaves.\n");
    try b.s("# A raise is a claim of its own. Write the tour again from the graph rather than by hand.\n");
    if (o.input.len > 0) {
        try b.s("# Walked once for each input by `testoor property`, which gives the input in TESTOOR_INPUT.\n\n");
        try b.s(try std.fmt.allocPrint(a, "xTestoorInput = TestoorInput(\"{s}\")\n", .{o.input}));
    }
    const sh = o.show;
    for (f.triples) |t| {
        if (!t.walked) continue;
        if (o.input.len > 0) {
            const make = try std.fmt.allocPrint(a, "new {s}(xTestoorInput)", .{t.class});
            try b.s("\nScenario(\"");
            try b.s(t.class);
            try b.s(": ");
            try b.s(t.verb);
            try b.s(", ");
            try b.s(t.verbed);
            try b.s(" and ");
            try b.s(t.verbq);
            try b.s("\")\n");
            try b.s("try\n");
            try b.s(try std.fmt.allocPrint(a, "\toA = {s}\n\toA.{s}()\n\ttA = {s}(oA.Content())\n", .{ make, t.verb, sh }));
            try b.s(try std.fmt.allocPrint(a, "\toB = {s}\n\ttB = {s}(oB.{s}())\n\ttKept = {s}(oB.Content())\n", .{ make, sh, t.verbed, sh }));
            try b.s(try std.fmt.allocPrint(a, "\ttFresh = {s}(({s}).Content())\n\ttC = {s}(({s}).{s}().Content())\n", .{ sh, make, sh, make, t.verbq }));
            try b.s(try std.fmt.allocPrint(a, "\tThen(\"{s}.{s} in place holds what {s} answers\", tA, tB)\n", .{ t.class, t.verb, t.verbed }));
            try b.s(try std.fmt.allocPrint(a, "\tThen(\"{s}.{s} leaves its object as it was\", tKept, tFresh)\n", .{ t.class, t.verbed }));
            try b.s(try std.fmt.allocPrint(a, "\tThen(\"{s}.{s} answers the object {s} leaves\", tC, tA)\n", .{ t.class, t.verbq, t.verb }));
            try b.s("catch e\n");
            // the text built at run time, as the library's form builds it, so the face counts the claim only when it happens
            try b.s(try std.fmt.allocPrint(a, "\tThen(\"{s}.{s}, {s} and {s} raise \" + \"nothing\", e, \"\")\n", .{ t.class, t.verb, t.verbed, t.verbq }));
            try b.s("end\n");
            continue;
        }
        const d = domainOf(t.class, given).?;
        try b.s("\nScenario(\"");
        try b.s(t.class);
        try b.s(": ");
        try b.s(t.verb);
        try b.s(", ");
        try b.s(t.verbed);
        try b.s(" and ");
        try b.s(t.verbq);
        try b.s("\")\n");
        for (d.samples, 1..) |sample, k| {
            const make = try std.fmt.allocPrint(a, "new {s}({s})", .{ t.class, sample });
            try b.s("\ttry\n");
            try b.s(try std.fmt.allocPrint(a, "\t\toA = {s}\n\t\toA.{s}()\n\t\ttA = {s}(oA.Content())\n", .{ make, t.verb, sh }));
            try b.s(try std.fmt.allocPrint(a, "\t\toB = {s}\n\t\ttB = {s}(oB.{s}())\n\t\ttKept = {s}(oB.Content())\n", .{ make, sh, t.verbed, sh }));
            try b.s(try std.fmt.allocPrint(a, "\t\ttFresh = {s}(({s}).Content())\n\t\ttC = {s}(({s}).{s}().Content())\n", .{ sh, make, sh, make, t.verbq }));
            try b.s(try std.fmt.allocPrint(a, "\t\tThen(\"{s}.{s} in place holds what {s} answers, on input {d}\", tA, tB)\n", .{ t.class, t.verb, t.verbed, k }));
            try b.s(try std.fmt.allocPrint(a, "\t\tThen(\"{s}.{s} leaves its object as it was, on input {d}\", tKept, tFresh)\n", .{ t.class, t.verbed, k }));
            try b.s(try std.fmt.allocPrint(a, "\t\tThen(\"{s}.{s} answers the object {s} leaves, on input {d}\", tC, tA)\n", .{ t.class, t.verbq, t.verb, k }));
            try b.s("\tcatch e\n");
            try b.s(try std.fmt.allocPrint(a, "\t\tThen(\"{s}.{s}, {s} and {s} raise nothing on input \" + \"{d}\", e, \"\")\n", .{ t.class, t.verb, t.verbed, t.verbq, k }));
            try b.s("\tend\n");
        }
        try b.s("EndScenario()\n");
    }
    if (o.input.len > 0) return b.done();
    try b.s("\nSummary()\n");
    return b.done();
}

/// the claims the tour holds: three for each input of each triple walked
pub fn claimsOf(f: Found) usize {
    var n: usize = 0;
    for (f.triples) |t| {
        if (t.walked) n += 3 * t.inputs;
    }
    return n;
}

pub fn recordJson(a: Allocator, f: Found, graph_file: []const u8) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"excursions\",\"protocol\":3,\"subject\":");
    try b.js(f.subject);
    try b.s(",\"graph\":");
    try b.js(graph_file);
    try b.s(",\"classes\":");
    try b.int(@intCast(f.classes));
    try b.s(",\"walked\":");
    try b.int(@intCast(f.walked));
    try b.s(",\"claims\":");
    try b.int(@intCast(claimsOf(f)));
    try b.s(",\"not_walked\":{\"with_parameters\":");
    try b.int(@intCast(f.with_parameters));
    try b.s(",\"of_chance\":");
    try b.int(@intCast(f.of_chance));
    try b.s(",\"no_domain\":");
    try b.int(@intCast(f.no_domain));
    try b.s(",\"unread\":");
    try b.int(@intCast(f.unread));
    try b.s("},\"triples\":[");
    for (f.triples, 0..) |t, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"class\":");
        try b.js(t.class);
        try b.s(",\"verb\":");
        try b.js(t.verb);
        try b.s(",\"verbed\":");
        try b.js(t.verbed);
        try b.s(",\"verbq\":");
        try b.js(t.verbq);
        try b.s(",\"file\":");
        try b.js(t.file);
        try b.s(",\"lines\":[");
        for (t.lines, 0..) |l, i| {
            if (i > 0) try b.c(',');
            try b.int(l);
        }
        try b.s("],\"parameters\":[");
        for (t.arity, 0..) |ar, i| {
            if (i > 0) try b.c(',');
            if (ar) |n| try b.int(n) else try b.s("null");
        }
        try b.s("],\"walked\":");
        try b.s(if (t.walked) "true" else "false");
        if (t.walked) {
            try b.s(",\"domain\":");
            try b.js(t.domain);
            try b.s(",\"inputs\":");
            try b.int(@intCast(t.inputs));
        } else {
            try b.s(",\"why\":");
            try b.js(t.why);
        }
        try b.c('}');
    }
    try b.s("]}\n");
    return b.done();
}

// ── constraint-derived claims (P7) ───────────────────────────

/// an invariant on a kind of method: those whose name begins with `prefix` at a word's boundary (the next letter upper
/// case, or a digit) and that take no parameter; `holds` is an expression of the tour's language over `xA`, the method's
/// answer on a fresh object of an input of its class's domain, that must answer true
pub const Invariant = struct { name: []const u8, prefix: []const u8, holds: []const u8 };

pub const Site = struct { class: []const u8, method: []const u8, file: []const u8, line: i64, rule: usize, walked: bool, domain: []const u8 = "", why: []const u8 = "" };

fn atBoundary(name: []const u8, prefix: []const u8) bool {
    if (name.len <= prefix.len or !std.mem.startsWith(u8, name, prefix)) return false;
    // a name ending in Q answers an object by the library's convention (IsPairQ, NumberOfItemsQ): no invariant on an
    // answer reaches it
    if (name[name.len - 1] == 'Q' and name.len > prefix.len + 1) return false;
    const ch = name[prefix.len];
    return std.ascii.isUpper(ch) or std.ascii.isDigit(ch);
}

/// every method an invariant reaches, by class and name; walked when it takes no parameter and its class has a domain
pub fn invariantSites(a: Allocator, g: G.Graph, reader: M.Reader, rules: []const Invariant, only: []const []const u8, given: []const Given) ![]const Site {
    var out: std.ArrayList(Site) = .empty;
    var lines_of = std.StringHashMap([]const []const u8).init(a);
    var seen = std.StringHashMap(void).init(a);
    for (g.nodes) |n| {
        if (!std.ascii.eqlIgnoreCase(n.kind, "method")) continue;
        const dot = std.mem.lastIndexOfScalar(u8, n.id, '.') orelse continue;
        const cls = n.id[0..dot];
        const name = n.id[dot + 1 ..];
        if (only.len > 0) {
            var wanted = false;
            for (only) |o| {
                if (std.ascii.eqlIgnoreCase(o, cls)) wanted = true;
            }
            if (!wanted) continue;
        }
        for (rules, 0..) |r, ri| {
            if (!atBoundary(name, r.prefix)) continue;
            const key = try std.fmt.allocPrint(a, "{d}" ++ "\x00" ++ "{s}", .{ ri, try T.lowerAscii(a, n.id) });
            if (seen.contains(key)) continue;
            try seen.put(key, {});
            var site = Site{ .class = cls, .method = name, .file = n.file, .line = n.line, .rule = ri, .walked = false };
            const ls = lines_of.get(n.file) orelse blk: {
                const text = reader.read(reader.ctx, a, n.file) orelse break :blk &[_][]const u8{};
                var split: std.ArrayList([]const u8) = .empty;
                var it = std.mem.splitScalar(u8, text, '\n');
                while (it.next()) |l| try split.append(a, l);
                try lines_of.put(n.file, split.items);
                break :blk split.items;
            };
            const ar: ?i64 = if (n.line >= 1 and n.line <= ls.len) arityOf(ls[@intCast(n.line - 1)]) else null;
            if (ar == null) {
                site.why = "its definition line could not be read";
            } else if (ar.? != 0) {
                site.why = "takes parameters";
            } else if (domainOf(cls, given)) |d| {
                site.walked = true;
                site.domain = d.name;
            } else {
                site.why = "no domain of inputs for its class";
            }
            try out.append(a, site);
        }
    }
    std.mem.sort(Site, out.items, {}, struct {
        fn lt(_: void, x: Site, y: Site) bool {
            if (x.rule != y.rule) return x.rule < y.rule;
            const c = std.ascii.orderIgnoreCase(x.class, y.class);
            if (c != .eq) return c == .lt;
            return std.ascii.lessThanIgnoreCase(x.method, y.method);
        }
    }.lt);
    return out.items;
}

/// the tour of the invariants: a stop a rule and class, a claim a method and input
pub fn invariantTour(a: Allocator, sites: []const Site, rules: []const Invariant, loads: []const []const u8, given: []const Given, subject: []const u8) ![]u8 {
    var b = T.Buf.init(a);
    for (loads) |l| {
        try b.s("load \"");
        try b.s(l);
        try b.s("\"\n");
    }
    try b.s("\n# Constraint-derived claims written by `testoor invariants` from the graph of ");
    try b.s(if (subject.len > 0) subject else "the unit");
    try b.s(" (TESTOOR_PROTOCOL_3.md 6.16).\n# Each invariant is declared on a kind of method and claimed of every one of them, on each input of its class's\n");
    try b.s("# domain. A raise is a claim of its own. Write the tour again from the graph and the rules rather than by hand.\n");
    var cur_rule: ?usize = null;
    var cur_class: []const u8 = "";
    var open = false;
    for (sites) |st| {
        if (!st.walked) continue;
        if (cur_rule == null or cur_rule.? != st.rule or !std.mem.eql(u8, cur_class, st.class)) {
            if (open) try b.s("EndScenario()\n");
            try b.s(try std.fmt.allocPrint(a, "\nScenario(\"{s}: {s}\")\n", .{ st.class, rules[st.rule].name }));
            cur_rule = st.rule;
            cur_class = st.class;
            open = true;
        }
        const d = domainOf(st.class, given).?;
        for (d.samples, 1..) |sample, k| {
            try b.s("\ttry\n");
            try b.s(try std.fmt.allocPrint(a, "\t\txA = (new {s}({s})).{s}()\n", .{ st.class, sample, st.method }));
            try b.s(try std.fmt.allocPrint(a, "\t\tThen(\"{s}.{s}: {s}, on input {d}\", {s}, true)\n", .{ st.class, st.method, rules[st.rule].name, k, rules[st.rule].holds }));
            try b.s("\tcatch e\n");
            try b.s(try std.fmt.allocPrint(a, "\t\tThen(\"{s}.{s} raises nothing on input \" + \"{d}\", e, \"\")\n", .{ st.class, st.method, k }));
            try b.s("\tend\n");
        }
    }
    if (open) try b.s("EndScenario()\n");
    try b.s("\nSummary()\n");
    return b.done();
}

pub fn invariantsJson(a: Allocator, sites: []const Site, rules: []const Invariant, graph_file: []const u8, given: []const Given) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"invariants\",\"protocol\":3,\"graph\":");
    try b.js(graph_file);
    try b.s(",\"rules\":[");
    for (rules, 0..) |r, k| {
        if (k > 0) try b.c(',');
        var reached: usize = 0;
        var walked: usize = 0;
        var claims: usize = 0;
        for (sites) |st| {
            if (st.rule != k) continue;
            reached += 1;
            if (st.walked) {
                walked += 1;
                claims += domainOf(st.class, given).?.samples.len;
            }
        }
        try b.s("{\"name\":");
        try b.js(r.name);
        try b.s(",\"prefix\":");
        try b.js(r.prefix);
        try b.s(",\"holds\":");
        try b.js(r.holds);
        try b.s(",\"methods\":");
        try b.int(@intCast(reached));
        try b.s(",\"walked\":");
        try b.int(@intCast(walked));
        try b.s(",\"claims\":");
        try b.int(@intCast(claims));
        try b.c('}');
    }
    try b.s("],\"sites\":[");
    for (sites, 0..) |st, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"rule\":");
        try b.int(@intCast(st.rule));
        try b.s(",\"class\":");
        try b.js(st.class);
        try b.s(",\"method\":");
        try b.js(st.method);
        try b.s(",\"file\":");
        try b.js(st.file);
        try b.s(",\"line\":");
        try b.int(st.line);
        try b.s(",\"walked\":");
        try b.s(if (st.walked) "true" else "false");
        if (st.walked) {
            try b.s(",\"domain\":");
            try b.js(st.domain);
        } else {
            try b.s(",\"why\":");
            try b.js(st.why);
        }
        try b.c('}');
    }
    try b.s("]}\n");
    return b.done();
}

// ── tests ────────────────────────────────────────────────────

test "the past forms of a verb, and the operations of chance" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const has = struct {
        fn f(xs: []const []const u8, x: []const u8) bool {
            for (xs) |y| {
                if (std.mem.eql(u8, x, y)) return true;
            }
            return false;
        }
    }.f;
    try testing.expect(has(try pastForms(a, "sort"), "sorted"));
    try testing.expect(has(try pastForms(a, "uppercase"), "uppercased"));
    try testing.expect(has(try pastForms(a, "trim"), "trimmed"));
    try testing.expect(has(try pastForms(a, "copy"), "copied"));
    // a form is a candidate only: "flattenned" is offered too, and no class defines it, so it matches nothing
    try testing.expect(has(try pastForms(a, "flatten"), "flattened"));
    try testing.expect(!has(try pastForms(a, "show"), "showwed"));
    try testing.expect(ofChance("Shuffle") and ofChance("RandomizeItems") and !ofChance("Sort"));
}

test "the parameters a definition line declares" {
    try testing.expectEqual(@as(?i64, 0), arityOf("\tdef Sort"));
    try testing.expectEqual(@as(?i64, 0), arityOf("  def Sort()"));
    try testing.expectEqual(@as(?i64, 1), arityOf("def Trim(pcChar)"));
    try testing.expectEqual(@as(?i64, 2), arityOf("func Mid( tStr, nAt )"));
    try testing.expectEqual(@as(?i64, 0), arityOf("FUNC @Split"));
    try testing.expectEqual(@as(?i64, null), arityOf("\treturn 1"));
    try testing.expectEqual(@as(?i64, null), arityOf("def ("));
}

test "the triples of a graph: walked when they take nothing, are not of chance and have a domain; else named with why" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const J = @import("testoor_json.zig");
    const g = try G.fromValue(a, try J.parse(a,
        \\{"testoor":"graph","protocol":2,"subject":"bag","fold":"ascii","nodes":[
        \\{"id":"stzList.Sort","name":"Sort","kind":"method","file":"b.haro","line":1},
        \\{"id":"stzList.SortQ","name":"SortQ","kind":"method","file":"b.haro","line":2},
        \\{"id":"stzList.Sorted","name":"Sorted","kind":"method","file":"b.haro","line":3},
        \\{"id":"stzList.Trim","name":"Trim","kind":"method","file":"b.haro","line":4},
        \\{"id":"stzList.TrimQ","name":"TrimQ","kind":"method","file":"b.haro","line":5},
        \\{"id":"stzList.Trimmed","name":"Trimmed","kind":"method","file":"b.haro","line":6},
        \\{"id":"stzList.Shuffle","name":"Shuffle","kind":"method","file":"b.haro","line":7},
        \\{"id":"stzList.ShuffleQ","name":"ShuffleQ","kind":"method","file":"b.haro","line":8},
        \\{"id":"stzList.Shuffled","name":"Shuffled","kind":"method","file":"b.haro","line":9},
        \\{"id":"Crate.Pack","name":"Pack","kind":"method","file":"b.haro","line":10},
        \\{"id":"Crate.PackQ","name":"PackQ","kind":"method","file":"b.haro","line":11},
        \\{"id":"Crate.Packed","name":"Packed","kind":"method","file":"b.haro","line":12},
        \\{"id":"Crate.Lone","name":"Lone","kind":"method","file":"b.haro","line":13},
        \\{"id":"Free","name":"Free","kind":"function","file":"b.haro","line":14}],"edges":[]}
    ));
    const Src = struct {
        fn read(_: *const anyopaque, _: Allocator, file: []const u8) ?[]const u8 {
            if (!std.mem.eql(u8, file, "b.haro")) return null;
            return "\tdef Sort\n\tdef SortQ\n\tdef Sorted()\n\tdef Trim(p)\n\tdef TrimQ(p)\n\tdef Trimmed(p)\n\tdef Shuffle\n" ++
                "\tdef ShuffleQ\n\tdef Shuffled\n\tdef Pack\n\tdef PackQ\n\tdef Packed\n\tdef Lone\nfunc Free\n";
        }
    };
    const dummy: u8 = 0;
    const reader = M.Reader{ .ctx = @ptrCast(&dummy), .read = Src.read };
    const f = try find(a, g, reader, &.{}, &.{});
    try testing.expectEqual(@as(usize, 4), f.triples.len);
    try testing.expectEqual(@as(usize, 2), f.classes);
    // Crate first (by class), then stzList's Shuffle, Sort, Trim (by verb)
    try testing.expectEqualStrings("Pack", f.triples[0].verb);
    try testing.expect(!f.triples[0].walked);
    try testing.expectEqualStrings("no domain of inputs for its class", f.triples[0].why);
    try testing.expectEqualStrings("Shuffle", f.triples[1].verb);
    try testing.expectEqualStrings("of chance: its answer changes from call to call", f.triples[1].why);
    try testing.expectEqualStrings("Sort", f.triples[2].verb);
    try testing.expect(f.triples[2].walked);
    try testing.expectEqualStrings("lists", f.triples[2].domain);
    try testing.expectEqualStrings("Trim", f.triples[3].verb);
    try testing.expectEqualStrings("takes parameters: 1, 1 and 1", f.triples[3].why);
    try testing.expectEqual(@as(usize, 1), f.walked);
    try testing.expectEqual(@as(usize, 3 * 7), claimsOf(f));
    // a domain given by name walks Crate's triple too
    const f2 = try find(a, g, reader, &.{"crate"}, &.{.{ .class = "Crate", .domain = "numbers" }});
    try testing.expectEqual(@as(usize, 1), f2.triples.len);
    try testing.expect(f2.triples[0].walked);
    try testing.expectEqualStrings("numbers", f2.triples[0].domain);
    const tour = try tourSource(a, f2, &.{ "lib.haro", "_narrated.haro" }, &.{.{ .class = "Crate", .domain = "numbers" }});
    try testing.expect(std.mem.indexOf(u8, tour, "load \"lib.haro\"\nload \"_narrated.haro\"\n") == 0);
    try testing.expect(std.mem.indexOf(u8, tour, "Scenario(\"Crate: Pack, Packed and PackQ\")") != null);
    try testing.expect(std.mem.indexOf(u8, tour, "\t\toA = new Crate(-3)\n\t\toA.Pack()\n") != null);
    try testing.expect(std.mem.indexOf(u8, tour, "Then(\"Crate.Packed leaves its object as it was, on input 4\", tKept, tFresh)") != null);
    try testing.expect(std.mem.indexOf(u8, tour, "raise nothing on input \" + \"4\", e, \"\")") != null);
    try testing.expect(std.mem.endsWith(u8, tour, "\nSummary()\n"));
    const rec = try recordJson(a, f, "g.json");
    try testing.expect(std.mem.indexOf(u8, rec, "\"walked\":1,\"claims\":21,\"not_walked\":{\"with_parameters\":1,\"of_chance\":1,\"no_domain\":1,\"unread\":0}") != null);
}

test "a tour walked once per input: every triple on the input testoor property gives, compared with the function named" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const J = @import("testoor_json.zig");
    const g = try G.fromValue(a, try J.parse(a,
        \\{"testoor":"graph","protocol":2,"subject":"shelf","fold":"ascii","nodes":[
        \\{"id":"PriceList.Sort","name":"Sort","kind":"method","file":"p.haro","line":1},
        \\{"id":"PriceList.SortQ","name":"SortQ","kind":"method","file":"p.haro","line":2},
        \\{"id":"PriceList.Sorted","name":"Sorted","kind":"method","file":"p.haro","line":3},
        \\{"id":"PriceList.Shuffle","name":"Shuffle","kind":"method","file":"p.haro","line":4},
        \\{"id":"PriceList.ShuffleQ","name":"ShuffleQ","kind":"method","file":"p.haro","line":5},
        \\{"id":"PriceList.Shuffled","name":"Shuffled","kind":"method","file":"p.haro","line":6}],"edges":[]}
    ));
    const Src = struct {
        fn read(_: *const anyopaque, _: Allocator, _: []const u8) ?[]const u8 {
            return "\tdef Sort\n\tdef SortQ\n\tdef Sorted\n\tdef Shuffle\n\tdef ShuffleQ\n\tdef Shuffled\n";
        }
    };
    const dummy: u8 = 0;
    const reader = M.Reader{ .ctx = @ptrCast(&dummy), .read = Src.read };
    // no domain is given for PriceList: the input stands for one
    const f = try findFrom(a, g, reader, &.{}, &.{}, "xs");
    try testing.expectEqual(@as(usize, 2), f.triples.len);
    try testing.expectEqualStrings("Shuffle", f.triples[0].verb);
    try testing.expect(!f.triples[0].walked);
    try testing.expect(f.triples[1].walked);
    try testing.expectEqualStrings("the input xs", f.triples[1].domain);
    try testing.expectEqual(@as(usize, 3), claimsOf(f));
    const tour = try tourSourceWith(a, f, &.{ "price_list.haro", "narrated.haro", "testoor_input.haro" }, &.{}, .{ .show = "TestoorShown", .input = "xs" });
    try testing.expect(std.mem.indexOf(u8, tour, "xTestoorInput = TestoorInput(\"xs\")\n") != null);
    try testing.expect(std.mem.indexOf(u8, tour, "\toA = new PriceList(xTestoorInput)\n\toA.Sort()\n\ttA = TestoorShown(oA.Content())\n") != null);
    try testing.expect(std.mem.indexOf(u8, tour, "Then(\"PriceList.Sorted leaves its object as it was\", tKept, tFresh)") != null);
    try testing.expect(std.mem.indexOf(u8, tour, "raise \" + \"nothing\", e, \"\")") != null);
    try testing.expect(std.mem.indexOf(u8, tour, "@@") == null);
    try testing.expect(std.mem.indexOf(u8, tour, "Summary()") == null and std.mem.indexOf(u8, tour, "EndScenario()") == null);
}

test "the domains: given by name first, then by the class's name" {
    try testing.expectEqualStrings("lists of lists", domainOf("stzListOfLists", &.{}).?.name);
    try testing.expectEqualStrings("texts", domainOf("stzStringCaseChanger", &.{}).?.name);
    try testing.expectEqualStrings("lists", domainOf("STZLIST", &.{}).?.name);
    try testing.expect(domainOf("stzListOfBytes", &.{}) == null);
    try testing.expectEqualStrings("lists of texts", domainOf("stzStringList", &.{}).?.name);
    try testing.expectEqualStrings("chars", domainOf("stzStringChar", &.{}).?.name);
    try testing.expect(!atBoundary("IsPairQ", "Is") and !atBoundary("NumberOfItemsBQ", "NumberOf") and atBoundary("IsQ2", "Is") and atBoundary("IsEmpty", "Is"));
    try testing.expect(std.mem.indexOf(u8, domainNamed("lists of lists").?.samples[0], "[[") == 0);
    try testing.expectEqualStrings("texts", domainOf("Box", &.{.{ .class = "box", .domain = "Texts" }}).?.name);
    try testing.expect(domainOf("Box", &.{.{ .class = "box", .domain = "colours" }}) == null);
}

test "an invariant on a kind of method: each one it reaches, at a word's boundary, walked when it takes nothing" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const J = @import("testoor_json.zig");
    const g = try G.fromValue(a, try J.parse(a,
        \\{"testoor":"graph","protocol":2,"subject":"bag","fold":"ascii","nodes":[
        \\{"id":"stzList.IsEmpty","name":"IsEmpty","kind":"method","file":"b.haro","line":1},
        \\{"id":"stzList.Isolate","name":"Isolate","kind":"method","file":"b.haro","line":2},
        \\{"id":"stzList.IsEqualTo","name":"IsEqualTo","kind":"method","file":"b.haro","line":3},
        \\{"id":"Crate.IsFull","name":"IsFull","kind":"method","file":"b.haro","line":4}],"edges":[]}
    ));
    const Src = struct {
        fn read(_: *const anyopaque, _: Allocator, file: []const u8) ?[]const u8 {
            if (!std.mem.eql(u8, file, "b.haro")) return null;
            return "\tdef IsEmpty\n\tdef Isolate\n\tdef IsEqualTo(p)\n\tdef IsFull\n";
        }
    };
    const dummy: u8 = 0;
    const reader = M.Reader{ .ctx = @ptrCast(&dummy), .read = Src.read };
    const rules = [_]Invariant{.{ .name = "a predicate answers yes or no", .prefix = "Is", .holds = "IsNumber(xA)" }};
    const sites = try invariantSites(a, g, reader, &rules, &.{}, &.{});
    // Isolate is no predicate: no boundary after Is
    try testing.expectEqual(@as(usize, 3), sites.len);
    try testing.expectEqualStrings("IsFull", sites[0].method);
    try testing.expectEqualStrings("no domain of inputs for its class", sites[0].why);
    try testing.expectEqualStrings("IsEmpty", sites[1].method);
    try testing.expect(sites[1].walked);
    try testing.expectEqualStrings("takes parameters", sites[2].why);
    const tour = try invariantTour(a, sites, &rules, &.{"lib.haro"}, &.{}, "bag");
    try testing.expect(std.mem.indexOf(u8, tour, "Scenario(\"stzList: a predicate answers yes or no\")") != null);
    try testing.expect(std.mem.indexOf(u8, tour, "\t\txA = (new stzList([3, 1, 2])).IsEmpty()\n\t\tThen(\"stzList.IsEmpty: a predicate answers yes or no, on input 3\", IsNumber(xA), true)\n") != null);
    const j = try invariantsJson(a, sites, &rules, "g.json", &.{});
    try testing.expect(std.mem.indexOf(u8, j, "\"methods\":3,\"walked\":1,\"claims\":7") != null);
}
