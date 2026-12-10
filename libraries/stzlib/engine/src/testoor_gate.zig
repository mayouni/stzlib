//! Testoor core -- the gate's stage of evidence, on a language declared in Haro (TESTOOR_PROTOCOL_3.md 6.22;
//! TESTOOR_ON_HARO.md rung 6, Testoor's side of it).
//!
//! A court made by Haro admits a refinement through five stages, each a rule of the language's declaration: the
//! sentence is written correctly, the value has its kind, the refined sentence is still valid, the author and the reason
//! are named, the posture reaches the point's floor. None of them runs the program that reads the sentence. `testoor
//! gate` asks the court first and, when the court admits, walks the tours that the refinement concerns on the sentence
//! as the refinement leaves it. It keeps the refinement only on their evidence; otherwise it removes what the court
//! wrote and refuses at a sixth stage, evidence, saying why.
//!
//!   the rules     `haro COURT refine SENTENCE REFINEMENT`, from the current folder: its first line is `admitted: ...`
//!                 or the words of a refusal, whose record on the second line names it (its `code`)
//!   the cascade   the functions that read the value, which the program's authors list by the value's seat in a points
//!                 file, and their callers' closure in the program's graph (the impact record's `reach`)
//!   the tours     those whose source names a function of the cascade (the impact record's `selected`); a graph that is
//!                 not complete selects every tour, as for any change
//!   the walk      each tour is given the refined sentence's path in TESTOOR_SUBJECT, and the run's seed
//!   the policy    what the evidence must be, by the proposal's posture and the value's tier (`decide`)
//!
//! This file holds what can be judged without running anything: the court's lines read, the refinement's text read and
//! rewritten for an option, the points, the policy, the decision, the comparison of two walks and the record. The
//! command that runs the court and the tours is in testoor_main.zig (`gateCmd`).
//!
//! Imports no Ring.

const std = @import("std");
const Allocator = std.mem.Allocator;
const T = @import("testoor_text.zig");
const J = @import("testoor_json.zig");
const V = @import("testoor_verdict.zig");

// ── the court's first line ───────────────────────────────────

pub const Admitted = struct {
    target: []const u8,
    posture: []const u8,
    /// the stages the court names, as it writes them: `structural + constraint + derivation + governance + trust`
    stages: []const u8,
    /// the file the court wrote the undo to
    inverse: []const u8,
};

/// `admitted: TARGET FROM -> TO [POSTURE] (STAGES passed); inverse in PATH`, or null for any other line
pub fn parseAdmitted(line: []const u8) ?Admitted {
    const head = "admitted: ";
    if (!T.startsWith(line, head)) return null;
    const rest = line[head.len..];
    const sp = std.mem.indexOfScalar(u8, rest, ' ') orelse return null;
    const close = std.mem.lastIndexOf(u8, rest, "] (") orelse return null;
    const open = std.mem.lastIndexOfScalar(u8, rest[0..close], '[') orelse return null;
    const after = rest[close + 3 ..];
    const passed = std.mem.indexOf(u8, after, " passed)") orelse return null;
    const inv = "; inverse in ";
    const at = std.mem.indexOf(u8, after, inv) orelse return null;
    return .{
        .target = rest[0..sp],
        .posture = rest[open + 1 .. close],
        .stages = after[0..passed],
        .inverse = T.trimSp(after[at + inv.len ..]),
    };
}

/// the name of a refusal: the `code` of the record on the court's second line, or "" when it prints none
pub fn refusalCode(a: Allocator, second_line: []const u8) []const u8 {
    const doc = J.parse(a, second_line) catch return "";
    const c = doc.get("code") orelse return "";
    return c.str_();
}

// ── the refinement's text ────────────────────────────────────

const Token = struct { word: bool, text: []const u8, start: usize, end: usize };

/// the words and the quoted texts of a refinement, in order, with the place of each; a line that begins with `--` is a
/// comment and gives none
fn tokens(a: Allocator, text: []const u8) ![]Token {
    var out: std.ArrayList(Token) = .empty;
    var i: usize = 0;
    var line_start = true;
    while (i < text.len) {
        const ch = text[i];
        if (ch == '\n') {
            line_start = true;
            i += 1;
            continue;
        }
        if (ch == ' ' or ch == '\t' or ch == '\r') {
            i += 1;
            continue;
        }
        if (line_start and ch == '-' and i + 1 < text.len and text[i + 1] == '-') {
            while (i < text.len and text[i] != '\n') i += 1;
            continue;
        }
        line_start = false;
        if (ch == '"') {
            const from = i + 1;
            var j = from;
            while (j < text.len and text[j] != '"') j += 1;
            try out.append(a, .{ .word = false, .text = text[from..j], .start = i, .end = @min(j + 1, text.len) });
            i = @min(j + 1, text.len);
            continue;
        }
        if (std.ascii.isAlphanumeric(ch) or ch == '_') {
            var j = i;
            while (j < text.len and (std.ascii.isAlphanumeric(text[j]) or text[j] == '_' or text[j] == '.')) j += 1;
            try out.append(a, .{ .word = true, .text = text[i..j], .start = i, .end = j });
            i = j;
            continue;
        }
        i += 1;
    }
    return out.items;
}

pub const Refinement = struct {
    target: []const u8 = "",
    kind: []const u8 = "",
    from: []const u8 = "",
    to: []const u8 = "",
    author: []const u8 = "",
    posture: []const u8 = "",
};

/// what a refinement's text states: the value after each of its keys, the first time the key is written
pub fn readRefinement(a: Allocator, text: []const u8) !Refinement {
    var r = Refinement{};
    const ts = try tokens(a, text);
    for (ts, 0..) |t, k| {
        if (!t.word or k + 1 >= ts.len) continue;
        const v = ts[k + 1].text;
        if (std.mem.eql(u8, t.text, "TARGET") and r.target.len == 0) r.target = v;
        if (std.mem.eql(u8, t.text, "KIND") and r.kind.len == 0) r.kind = v;
        if (std.mem.eql(u8, t.text, "FROM") and r.from.len == 0) r.from = v;
        if (std.mem.eql(u8, t.text, "TO") and r.to.len == 0) r.to = v;
        if (std.mem.eql(u8, t.text, "AUTHOR") and r.author.len == 0) r.author = v;
        if (std.mem.eql(u8, t.text, "POSTURE") and r.posture.len == 0) r.posture = v;
    }
    return r;
}

/// the refinement's text with the value after its first `TO` replaced by an option; null when the text states no `TO`
/// with a quoted value, or the option holds a quote, which a refinement's text cannot carry
pub fn withOption(a: Allocator, text: []const u8, option: []const u8) !?[]u8 {
    if (std.mem.indexOfScalar(u8, option, '"') != null) return null;
    const ts = try tokens(a, text);
    for (ts, 0..) |t, k| {
        if (!t.word or !std.mem.eql(u8, t.text, "TO") or k + 1 >= ts.len or ts[k + 1].word) continue;
        const v = ts[k + 1];
        return try std.fmt.allocPrint(a, "{s}\"{s}\"{s}", .{ text[0..v.start], option, text[v.end..] });
    }
    return null;
}

// ── the points: which functions read a value, and what a mistake in it costs ──

pub const Point = struct { seat: []const u8, read_by: []const []const u8, tier: i64 };

/// `{"points":[{"seat":"CEILING","read_by":["Ceiling"],"tier":3}]}`
pub fn readPoints(a: Allocator, doc: J.Value) ![]Point {
    const list = doc.get("points") orelse return error.NotPoints;
    var out: std.ArrayList(Point) = .empty;
    for (list.items()) |p| {
        const seat = p.get("seat") orelse return error.NotPoints;
        var readers: std.ArrayList([]const u8) = .empty;
        if (p.get("read_by")) |rb| for (rb.items()) |x| try readers.append(a, x.str_());
        try out.append(a, .{ .seat = seat.str_(), .read_by = readers.items, .tier = if (p.get("tier")) |x| x.int_() else 1 });
    }
    return out.items;
}

/// the seat of a target: what follows its last point, `CEILING` in `main.CEILING`
pub fn seatOf(target: []const u8) []const u8 {
    const dot = std.mem.lastIndexOfScalar(u8, target, '.') orelse return target;
    return target[dot + 1 ..];
}

/// the point a target names, by its seat, without regard to ASCII case
pub fn pointOf(points: []const Point, target: []const u8) ?Point {
    const seat = seatOf(target);
    for (points) |p| if (std.ascii.eqlIgnoreCase(p.seat, seat)) return p;
    return null;
}

// ── the policy ───────────────────────────────────────────────

pub const Policy = struct {
    /// an agent's refinement of a value of this tier or more needs every claim true
    agent_from_tier: i64 = 2,
    /// whether a trusted author's refinement may be kept with a claim that could not be judged
    trusted_unjudged: bool = true,
};

/// The policy as its court prints it for `check`: a first line `ok`, then one line for each seat of its first
/// declaration, `agent_from_tier N` and `trusted_unjudged allowed|refused` among them. A sentence the court did not
/// accept, or one that lacks a seat, is no policy: the gate then refuses to run, it never falls back on a default.
pub fn readPolicy(a: Allocator, check_output: []const u8) !Policy {
    const lines = try T.splitLines(a, check_output);
    if (lines.len == 0 or !std.mem.eql(u8, T.trimSp(lines[0]), "ok")) return error.NotAccepted;
    var p = Policy{};
    var seen_tier = false;
    var seen_unjudged = false;
    for (lines[1..]) |raw| {
        const l = T.trimSp(raw);
        if (T.startsWith(l, "agent_from_tier ")) {
            const v = T.parseNumber(T.trimSp(l["agent_from_tier ".len..])) orelse return error.NotAPolicy;
            p.agent_from_tier = @intFromFloat(v);
            seen_tier = true;
        } else if (T.startsWith(l, "trusted_unjudged ")) {
            const w = T.trimSp(l["trusted_unjudged ".len..]);
            if (std.mem.eql(u8, w, "allowed")) p.trusted_unjudged = true else if (std.mem.eql(u8, w, "refused")) p.trusted_unjudged = false else return error.NotAPolicy;
            seen_unjudged = true;
        }
    }
    if (!seen_tier or !seen_unjudged) return error.NotAPolicy;
    return p;
}

/// Haro's ladder of trust, lowest first; a word that is not on it stands below every rung
pub fn postureRank(posture: []const u8) u8 {
    if (std.mem.eql(u8, posture, "trusted")) return 4;
    if (std.mem.eql(u8, posture, "external")) return 3;
    if (std.mem.eql(u8, posture, "sandboxed")) return 2;
    if (std.mem.eql(u8, posture, "llm")) return 1;
    return 0;
}

pub const Counts = struct {
    tours: usize = 0,
    /// the first tour that did not run to its end, and how it ended
    unfinished: []const u8 = "",
    unfinished_end: []const u8 = "",
    kept: i64 = 0,
    diverged: i64 = 0,
    unreached: i64 = 0,
    unjudged: i64 = 0,
    unperceived: i64 = 0,
    wall_ms: f64 = 0,
};

pub fn countsOf(tours: []const V.Tour) Counts {
    var c = Counts{ .tours = tours.len };
    for (tours) |t| {
        c.kept += t.run.kept;
        c.diverged += t.run.diverged;
        c.unreached += t.run.unreached;
        c.unjudged += t.run.unjudged;
        c.unperceived += t.run.unperceived;
        c.wall_ms += t.run.wall_ms;
        if (c.unfinished.len == 0 and !std.mem.eql(u8, t.run.end, "finished")) {
            c.unfinished = t.file;
            c.unfinished_end = t.run.end;
        }
    }
    return c;
}

pub const Decision = struct { kept: bool, why: []const u8 };

/// The stage of evidence (TESTOOR_PROTOCOL_3.md 6.15's floor, on a court's postures). In this order, the first that
/// applies:
///   a tour did not run to its end, or a claim's result was different        refuses every posture
///   no tour concerns the value, a claim was not reached or not judged       refuses a posture below `trusted` on a value
///                                                                           whose tier reaches the policy's
///   a claim was not judged                                                  refuses `trusted` too, when the policy says so
/// A claim left to a person's sense (unperceived) refuses nothing: a person's verdict is no part of this gate.
pub fn decide(a: Allocator, policy: Policy, posture: []const u8, tier: i64, c: Counts) !Decision {
    if (c.unfinished.len > 0) return .{ .kept = false, .why = try std.fmt.allocPrint(a, "a tour did not run to its end: {s} {s}", .{ c.unfinished, c.unfinished_end }) };
    if (c.diverged > 0) return .{ .kept = false, .why = "a claim's result was different" };
    const below = postureRank(posture) < postureRank("trusted");
    const held = below and tier >= policy.agent_from_tier;
    if (held) {
        const rule = try std.fmt.allocPrint(a, "a proposal of posture {s} on a value of tier {d} needs every claim true (the policy asks it from tier {d})", .{ posture, tier, policy.agent_from_tier });
        if (c.tours == 0) return .{ .kept = false, .why = try std.fmt.allocPrint(a, "no tour concerns the value: {s}", .{rule}) };
        if (c.unreached > 0) return .{ .kept = false, .why = try std.fmt.allocPrint(a, "a claim was not reached: {s}", .{rule}) };
        if (c.unjudged > 0) return .{ .kept = false, .why = try std.fmt.allocPrint(a, "a claim could not be judged: {s}", .{rule}) };
    }
    if (c.unjudged > 0 and !below and !policy.trusted_unjudged) return .{ .kept = false, .why = "a claim could not be judged, and the policy refuses that of a trusted author too" };
    return .{ .kept = true, .why = "" };
}

// ── the claims of a walk, and two walks compared ─────────────

pub const Row = struct { tour: []const u8, stop: []const u8, claim: []const u8, state: []const u8 };

/// every claim of the tours walked, in order, each tour named by its file's last part
pub fn rowsOf(a: Allocator, tours: []const V.Tour) ![]Row {
    var out: std.ArrayList(Row) = .empty;
    for (tours) |t| {
        for (t.run.stops) |s| {
            for (s.claims.items) |c| try out.append(a, .{ .tour = std.fs.path.basename(t.file), .stop = s.title, .claim = c.claim, .state = c.state.name() });
        }
    }
    return out.items;
}

pub const Differing = struct { tour: []const u8, stop: []const u8, claim: []const u8, first: []const u8, other: []const u8 };

fn stateIn(rows: []const Row, r: Row) []const u8 {
    for (rows) |x| {
        if (std.mem.eql(u8, x.tour, r.tour) and std.mem.eql(u8, x.stop, r.stop) and std.mem.eql(u8, x.claim, r.claim)) return x.state;
    }
    return "absent";
}

/// the claims whose state in `other` is not their state in `first`, and those that only one of the two holds (`absent`)
pub fn differing(a: Allocator, first: []const Row, other: []const Row) ![]Differing {
    var out: std.ArrayList(Differing) = .empty;
    for (first) |r| {
        const now = stateIn(other, r);
        if (!std.mem.eql(u8, now, r.state)) try out.append(a, .{ .tour = r.tour, .stop = r.stop, .claim = r.claim, .first = r.state, .other = now });
    }
    for (other) |r| {
        if (std.mem.eql(u8, stateIn(first, r), "absent")) try out.append(a, .{ .tour = r.tour, .stop = r.stop, .claim = r.claim, .first = "absent", .other = r.state });
    }
    return out.items;
}

// ── the record ───────────────────────────────────────────────

pub const Record = struct {
    verdict: []const u8,
    /// "", "rules" or "evidence": the stage that refused
    stage: []const u8 = "",
    why: []const u8 = "",
    court: []const u8,
    sentence: []const u8,
    refinement: []const u8,
    stated: Refinement,
    admitted: bool,
    stages: []const u8 = "",
    code: []const u8 = "",
    words: []const u8 = "",
    point: ?Point = null,
    cascade: []const []const u8 = &.{},
    complete: bool = true,
    folder: []const u8 = "",
    walked: []const []const u8 = &.{},
    left_out: []const []const u8 = &.{},
    graph: []const u8 = "",
    points: []const u8 = "",
    policy: Policy = .{},
    policy_from: []const u8 = "",
    policy_court: []const u8 = "",
    seed: f64 = 0,
    counts: Counts = .{},
    claims: []const Row = &.{},
    refined: []const u8 = "",
    inverse: []const u8 = "",
};

fn strList(b: *T.Buf, xs: []const []const u8) !void {
    try b.c('[');
    for (xs, 0..) |x, k| {
        if (k > 0) try b.c(',');
        try b.js(x);
    }
    try b.c(']');
}

/// a part of the record that begins a line of its own
fn top(b: *T.Buf, key: []const u8, value: []const u8) !void {
    try b.s(",\n ");
    try b.js(key);
    try b.c(':');
    try b.js(value);
}

fn kv(b: *T.Buf, key: []const u8, value: []const u8) !void {
    try b.c(',');
    try b.js(key);
    try b.c(':');
    try b.js(value);
}

/// the record of one refinement at the gate: what was proposed, what the rules said, the cascade, the tours walked with
/// their seed and each claim's state, and the verdict. It names everything the same walk needs to be made again. One part
/// to a line and one claim to a line: a person reads it too.
pub fn recordJson(a: Allocator, r: Record) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"gate\",\"protocol\":3,\"verdict\":");
    try b.js(r.verdict);
    try top(&b, "stage", r.stage);
    try top(&b, "why", r.why);
    try top(&b, "court", r.court);
    try top(&b, "sentence", r.sentence);
    try top(&b, "refinement", r.refinement);
    try top(&b, "target", r.stated.target);
    try top(&b, "from", r.stated.from);
    try top(&b, "to", r.stated.to);
    try top(&b, "author", r.stated.author);
    try top(&b, "posture", r.stated.posture);
    try b.s(",\n \"rules\":{\"admitted\":");
    try b.s(if (r.admitted) "true" else "false");
    try kv(&b, "stages", r.stages);
    try kv(&b, "code", r.code);
    try kv(&b, "words", r.words);
    try b.c('}');
    if (r.point) |p| {
        try b.s(",\n \"point\":{\"seat\":");
        try b.js(p.seat);
        try b.s(",\"read_by\":");
        try strList(&b, p.read_by);
        try b.s(",\"tier\":");
        try b.int(p.tier);
        try b.c('}');
        try b.s(",\n \"cascade\":");
        try strList(&b, r.cascade);
        try b.s(",\n \"complete\":");
        try b.s(if (r.complete) "true" else "false");
        try b.s(",\n \"tours\":{\"folder\":");
        try b.js(r.folder);
        try b.s(",\"walked\":");
        try strList(&b, r.walked);
        try b.s(",\"left_out\":");
        try strList(&b, r.left_out);
        try b.c('}');
        try top(&b, "graph", r.graph);
        try top(&b, "points", r.points);
        try b.s(",\n \"policy\":{\"agent_from_tier\":");
        try b.int(r.policy.agent_from_tier);
        try kv(&b, "trusted_unjudged", if (r.policy.trusted_unjudged) "allowed" else "refused");
        try kv(&b, "from", r.policy_from);
        try kv(&b, "court", r.policy_court);
        try b.c('}');
        try b.s(",\n \"seed\":");
        try b.num(r.seed);
        try b.s(",\n \"counts\":{\"kept\":");
        try b.int(r.counts.kept);
        try b.s(",\"diverged\":");
        try b.int(r.counts.diverged);
        try b.s(",\"unreached\":");
        try b.int(r.counts.unreached);
        try b.s(",\"unjudged\":");
        try b.int(r.counts.unjudged);
        try b.s(",\"unperceived\":");
        try b.int(r.counts.unperceived);
        try b.c('}');
        try b.s(",\n \"claims\":[");
        for (r.claims, 0..) |c, k| {
            if (k > 0) try b.c(',');
            try b.s("\n  {\"tour\":");
            try b.js(c.tour);
            try kv(&b, "stop", c.stop);
            try kv(&b, "claim", c.claim);
            try kv(&b, "state", c.state);
            try b.c('}');
        }
        try b.c(']');
    }
    try top(&b, "refined", r.refined);
    try top(&b, "inverse", r.inverse);
    try b.s("}\n");
    return b.done();
}

/// the claims a record holds, for a walk made again to be compared with
pub fn rowsOfRecord(a: Allocator, doc: J.Value) ![]Row {
    var out: std.ArrayList(Row) = .empty;
    const list = doc.get("claims") orelse return out.items;
    for (list.items()) |c| try out.append(a, .{
        .tour = if (c.get("tour")) |x| x.str_() else "",
        .stop = if (c.get("stop")) |x| x.str_() else "",
        .claim = if (c.get("claim")) |x| x.str_() else "",
        .state = if (c.get("state")) |x| x.str_() else "",
    });
    return out.items;
}

// ── tests ────────────────────────────────────────────────────

const testing = std.testing;

test "the court's first line: an admitted refinement, its posture, its stages and its undo" {
    const ad = parseAdmitted("admitted: main.CEILING 5000000 -> 9000000 [external] (structural + constraint + derivation + governance + trust passed); inverse in ledger/bank.ledger.revert.rfn").?;
    try testing.expectEqualStrings("main.CEILING", ad.target);
    try testing.expectEqualStrings("external", ad.posture);
    try testing.expectEqualStrings("structural + constraint + derivation + governance + trust", ad.stages);
    try testing.expectEqualStrings("ledger/bank.ledger.revert.rfn", ad.inverse);
    // a value that holds brackets and spaces: the posture is the last bracket before the stages
    const words = parseAdmitted("admitted: daily_cash.MESSAGE A [first] word -> Another [word] here [llm] (structural + trust passed); inverse in x.revert.rfn").?;
    try testing.expectEqualStrings("llm", words.posture);
    try testing.expectEqualStrings("structural + trust", words.stages);
    // a refusal's words are no admission
    try testing.expect(parseAdmitted("ledger (line 3): trust: posture :llm below the required floor :external for 'main.CEILING' [Art. 6 trust_hierarchy]") == null);
}

test "a refusal by the rules is named by the code of its record" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    try testing.expectEqualStrings("TRUST_FLOOR", refusalCode(a, "{\"code\": \"TRUST_FLOOR\", \"severity\": \"error\", \"cites\": [\"rule:trust-floor\", \"article:6\"]}"));
    try testing.expectEqualStrings("", refusalCode(a, "not a record"));
}

const rfn_text =
    \\-- message.rfn -- a model proposes better words. TO "this comment's words" are not read.
    \\DEFINE REFINE kinder_words AS (
    \\  TARGET "daily_cash.MESSAGE", KIND field,
    \\  FROM "A posting above the day's limit waits", TO "This posting passes the day's limit; TO the treasurer",
    \\  AUTHOR "aicha", POSTURE llm,
    \\  REASON "the words should say what happens next, and TO whom"
    \\) RATIONALE "The words of a refusal are a field"
;

test "a refinement's text: its target, its two values, its author and its posture; a comment and a text hold no key" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const r = try readRefinement(a, rfn_text);
    try testing.expectEqualStrings("daily_cash.MESSAGE", r.target);
    try testing.expectEqualStrings("field", r.kind);
    try testing.expectEqualStrings("A posting above the day's limit waits", r.from);
    try testing.expectEqualStrings("This posting passes the day's limit; TO the treasurer", r.to);
    try testing.expectEqualStrings("aicha", r.author);
    try testing.expectEqualStrings("llm", r.posture);
}

test "an option takes the place of the refinement's TO, and of nothing else" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const text = (try withOption(a, rfn_text, "Other words")).?;
    const r = try readRefinement(a, text);
    try testing.expectEqualStrings("Other words", r.to);
    try testing.expectEqualStrings("A posting above the day's limit waits", r.from);
    try testing.expect(std.mem.indexOf(u8, text, "TO \"this comment's words\"") != null);
    // an option cannot carry a quote, and a text with no TO takes no option
    try testing.expect((try withOption(a, rfn_text, "a \"quoted\" word")) == null);
    try testing.expect((try withOption(a, "DEFINE REFINE x AS ( TARGET \"a.B\" )", "v")) == null);
}

test "the points: a target is found by its seat, without regard to case" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const doc = try J.parse(a, "{\"points\":[{\"seat\":\"CEILING\",\"read_by\":[\"Ceiling\"],\"tier\":3},{\"seat\":\"message\",\"read_by\":[\"Message\",\"Words\"]}]}");
    const ps = try readPoints(a, doc);
    try testing.expectEqual(@as(usize, 2), ps.len);
    const c = pointOf(ps, "main.CEILING").?;
    try testing.expectEqual(@as(i64, 3), c.tier);
    try testing.expectEqualStrings("Ceiling", c.read_by[0]);
    const m = pointOf(ps, "daily_cash.MESSAGE").?;
    try testing.expectEqual(@as(i64, 1), m.tier);
    try testing.expectEqual(@as(usize, 2), m.read_by.len);
    try testing.expect(pointOf(ps, "main.HOLDER") == null);
    try testing.expectError(error.NotPoints, readPoints(a, try J.parse(a, "{\"seats\":[]}")));
}

test "the policy is read from its court's lines, and a sentence the court did not accept is no policy" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const p = try readPolicy(a, "ok\nname team\nrationale words\nagent_from_tier 3\ntrusted_unjudged refused\ncount POLICY 1\n");
    try testing.expectEqual(@as(i64, 3), p.agent_from_tier);
    try testing.expect(!p.trusted_unjudged);
    try testing.expectError(error.NotAccepted, readPolicy(a, "evidence (line 4): UNJUDGED is allowed or refused, not 'maybe'\n"));
    try testing.expectError(error.NotAPolicy, readPolicy(a, "ok\nname team\nagent_from_tier 2\n"));
    try testing.expectError(error.NotAPolicy, readPolicy(a, "ok\nagent_from_tier 2\ntrusted_unjudged perhaps\n"));
}

test "the stage of evidence: what refuses every posture, what refuses an agent, what a trusted author may keep" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const pol = Policy{};
    // every claim true: kept, whoever proposes
    try testing.expect((try decide(a, pol, "llm", 3, .{ .tours = 1, .kept = 2 })).kept);
    // a claim's result was different, or a tour that broke: refused, a trusted author's too
    try testing.expect(!(try decide(a, pol, "trusted", 1, .{ .tours = 1, .kept = 1, .diverged = 1 })).kept);
    const broke = try decide(a, pol, "trusted", 1, .{ .tours = 1, .unfinished = "t.haro", .unfinished_end = "broke" });
    try testing.expect(!broke.kept);
    try testing.expectEqualStrings("a tour did not run to its end: t.haro broke", broke.why);
    // a claim not judged: an agent on a value of tier 2 is refused, on a value of tier 1 it is kept; trusted is kept
    const agent = try decide(a, pol, "llm", 2, .{ .tours = 1, .kept = 1, .unjudged = 1 });
    try testing.expect(!agent.kept);
    try testing.expect(T.startsWith(agent.why, "a claim could not be judged: a proposal of posture llm on a value of tier 2 needs every claim true"));
    try testing.expect((try decide(a, pol, "llm", 1, .{ .tours = 1, .kept = 1, .unjudged = 1 })).kept);
    try testing.expect((try decide(a, pol, "trusted", 3, .{ .tours = 1, .kept = 1, .unjudged = 1 })).kept);
    // external and sandboxed stand below trusted, and so does a word that is no posture
    try testing.expect(!(try decide(a, pol, "external", 3, .{ .tours = 1, .kept = 1, .unjudged = 1 })).kept);
    try testing.expect(!(try decide(a, pol, "sandboxed", 3, .{ .tours = 1, .kept = 1, .unjudged = 1 })).kept);
    try testing.expect(!(try decide(a, pol, "somebody", 3, .{ .tours = 1, .kept = 1, .unjudged = 1 })).kept);
    // no tour concerns the value: an agent is refused, a trusted author is kept on the rules alone
    try testing.expect(!(try decide(a, pol, "llm", 2, .{})).kept);
    try testing.expect((try decide(a, pol, "trusted", 3, .{})).kept);
    // the policy can refuse a claim not judged of a trusted author too, and can hold agents from a higher tier only
    try testing.expect(!(try decide(a, .{ .trusted_unjudged = false }, "trusted", 1, .{ .tours = 1, .kept = 1, .unjudged = 1 })).kept);
    try testing.expect((try decide(a, .{ .agent_from_tier = 3 }, "llm", 2, .{ .tours = 1, .kept = 1, .unjudged = 1 })).kept);
    // a claim left to a person's sense refuses nothing
    try testing.expect((try decide(a, pol, "llm", 3, .{ .tours = 1, .kept = 1, .unperceived = 1 })).kept);
}

test "two walks compared: a claim in another state, and a claim that only one walk holds" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const first = [_]Row{
        .{ .tour = "day.haro", .stop = "One day", .claim = "ten payments", .state = "kept" },
        .{ .tour = "day.haro", .stop = "One day", .claim = "within the ceiling", .state = "kept" },
    };
    const same = [_]Row{ first[0], first[1] };
    try testing.expectEqual(@as(usize, 0), (try differing(a, &first, &same)).len);
    const other = [_]Row{
        .{ .tour = "day.haro", .stop = "One day", .claim = "ten payments", .state = "diverged" },
        .{ .tour = "day.haro", .stop = "One day", .claim = "a new claim", .state = "kept" },
    };
    const d = try differing(a, &first, &other);
    try testing.expectEqual(@as(usize, 3), d.len);
    try testing.expectEqualStrings("ten payments", d[0].claim);
    try testing.expectEqualStrings("kept", d[0].first);
    try testing.expectEqualStrings("diverged", d[0].other);
    try testing.expectEqualStrings("within the ceiling", d[1].claim);
    try testing.expectEqualStrings("absent", d[1].other);
    try testing.expectEqualStrings("a new claim", d[2].claim);
    try testing.expectEqualStrings("absent", d[2].first);
}

test "the record names what was proposed, what was walked and with which seed, and reads back its claims" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const rows = [_]Row{.{ .tour = "day_narrated.haro", .stop = "One day", .claim = "within the ceiling", .state = "kept" }};
    const text = try recordJson(a, .{
        .verdict = "kept",
        .court = "ledger_court.haro",
        .sentence = "ledger/bank.ledger",
        .refinement = "ledger/ceiling_external.rfn",
        .stated = .{ .target = "main.CEILING", .from = "5000000", .to = "9000000", .author = "the-core-banking-system", .posture = "external" },
        .admitted = true,
        .stages = "structural + trust",
        .point = .{ .seat = "CEILING", .read_by = &.{"Ceiling"}, .tier = 3 },
        .cascade = &.{ "Ceiling", "RoomLeft" },
        .folder = "gate",
        .walked = &.{"day_narrated.haro"},
        .left_out = &.{"message_narrated.haro"},
        .graph = "gate.graph.json",
        .points = "gate/points.json",
        .seed = 5,
        .counts = .{ .tours = 1, .kept = 1 },
        .claims = &rows,
        .refined = "ledger/bank.ledger.refined",
        .inverse = "ledger/bank.ledger.revert.rfn",
    });
    const doc = try J.parse(a, text);
    try testing.expectEqualStrings("gate", doc.get("testoor").?.str_());
    try testing.expectEqualStrings("kept", doc.get("verdict").?.str_());
    try testing.expectEqualStrings("main.CEILING", doc.get("target").?.str_());
    try testing.expectEqual(@as(f64, 5), doc.get("seed").?.num_());
    try testing.expectEqualStrings("RoomLeft", doc.get("cascade").?.items()[1].str_());
    try testing.expectEqualStrings("day_narrated.haro", doc.get("tours").?.get("walked").?.items()[0].str_());
    try testing.expectEqualStrings("allowed", doc.get("policy").?.get("trusted_unjudged").?.str_());
    const back = try rowsOfRecord(a, doc);
    try testing.expectEqual(@as(usize, 0), (try differing(a, &rows, back)).len);
    // a refinement the rules refused: no point, no walk, and the record says which rule
    const refused = try J.parse(a, try recordJson(a, .{
        .verdict = "refused",
        .stage = "rules",
        .court = "ledger_court.haro",
        .sentence = "ledger/bank.ledger",
        .refinement = "ledger/ceiling_llm.rfn",
        .stated = .{ .target = "main.CEILING", .posture = "llm" },
        .admitted = false,
        .code = "TRUST_FLOOR",
    }));
    try testing.expectEqualStrings("rules", refused.get("stage").?.str_());
    try testing.expectEqualStrings("TRUST_FLOOR", refused.get("rules").?.get("code").?.str_());
    try testing.expect(refused.get("cascade") == null);
}
