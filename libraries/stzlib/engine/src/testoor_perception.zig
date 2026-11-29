//! TR6 perception (roadmap P5; TESTOOR_PROTOCOL_3.md 6.13): the registry of what a person perceived, and the claims a
//! tour leaves to a person's sense.
//!
//! A counter measures DELIVERY -- frames, bytes, claims -- and a defect a person hears or sees is a delivery that
//! succeeded and was wrong (CENTRAL-PERCEPTGATE-01). So a claim only a sense can settle is not judged by the run: the tour
//! names it, `[testoor perceive ID]`, and its state is the registry's entry ID --
//!
//!   - `yes`: a person perceived the artefact and said it holds: the claim is **kept**;
//!   - `no`: a person said it does not: **diverged**;
//!   - `unperceived`, or no entry at all: **unperceived**, which is a state and not a failure (protocol 1, section 4).
//!
//! An entry names WHO perceived it (`by`), WHAT they said, in their words (`said`), and the date; a `yes` or `no` without a
//! person or their words is refused when it is recorded and is a finding when it is read. An entry still unperceived after
//! its `due` date is a finding of the court (`testoor perceptions`). This generalises the declared verdict the sound plane
//! kept for its voices (`StzSoundSingingVerdict()`: `:verdict`, `:by`, `:date`, `:said`) into one registry every plane
//! can use.
//!
//! The registry is a JSON file written one entry a line, so a person or a tool can read and change it, and
//! `testoor perceive` records a perception in it.
//!
//! Pure Zig: it links no language runtime.

const std = @import("std");
const Allocator = std.mem.Allocator;
const testing = std.testing;
const J = @import("testoor_json.zig");
const T = @import("testoor_text.zig");

pub const Said = enum {
    yes,
    no,
    unperceived,

    pub fn name(s: Said) []const u8 {
        return @tagName(s);
    }

    pub fn parse(t: []const u8) ?Said {
        if (std.ascii.eqlIgnoreCase(t, "yes")) return .yes;
        if (std.ascii.eqlIgnoreCase(t, "no")) return .no;
        if (std.ascii.eqlIgnoreCase(t, "unperceived")) return .unperceived;
        return null;
    }
};

pub const Entry = struct {
    id: []const u8,
    /// the sense that settles it: hearing, sight, touch, ...
    sense: []const u8 = "",
    /// the one thing to perceive, by a path a person can open
    artefact: []const u8 = "",
    /// the one act asked of the person
    act: []const u8 = "",
    /// the date by which it is owed a perception (YYYY-MM-DD), or ""
    due: []const u8 = "",
    verdict: Said = .unperceived,
    by: []const u8 = "",
    date: []const u8 = "",
    said: []const u8 = "",
};

pub const Registry = struct {
    entries: []const Entry = &.{},

    pub fn get(r: Registry, id: []const u8) ?Entry {
        for (r.entries) |e| {
            if (std.mem.eql(u8, e.id, id)) return e;
        }
        return null;
    }
};

fn strOf(v: J.Value, key: []const u8) []const u8 {
    return if (v.get(key)) |x| x.str_() else "";
}

/// a registry read from its JSON text; an entry with no id, or with a verdict that is none of the three, is refused
pub fn parse(a: Allocator, text: []const u8) !Registry {
    const v = J.parse(a, text) catch return error.NotJson;
    const items = (v.get("entries") orelse return error.NoEntries).items();
    var out: std.ArrayList(Entry) = .empty;
    for (items) |e| {
        const id = strOf(e, "id");
        if (id.len == 0) return error.EntryWithoutId;
        const verdict_text = strOf(e, "verdict");
        const verdict = if (verdict_text.len == 0) Said.unperceived else (Said.parse(verdict_text) orelse return error.UnknownVerdict);
        try out.append(a, .{
            .id = id,
            .sense = strOf(e, "sense"),
            .artefact = strOf(e, "artefact"),
            .act = strOf(e, "act"),
            .due = strOf(e, "due"),
            .verdict = verdict,
            .by = strOf(e, "by"),
            .date = strOf(e, "date"),
            .said = strOf(e, "said"),
        });
    }
    return .{ .entries = out.items };
}

/// the registry written one entry a line, the keys in one order, an empty field left out
pub fn write(a: Allocator, r: Registry) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"perceptions\",\"protocol\":3,\"entries\":[\n");
    for (r.entries, 0..) |e, k| {
        if (k > 0) try b.s(",\n");
        try b.s("{\"id\":");
        try b.js(e.id);
        const fields = [_][2][]const u8{ .{ "sense", e.sense }, .{ "artefact", e.artefact }, .{ "act", e.act }, .{ "due", e.due } };
        for (fields) |f| {
            if (f[1].len == 0) continue;
            try b.s(",\"");
            try b.s(f[0]);
            try b.s("\":");
            try b.js(f[1]);
        }
        try b.s(",\"verdict\":");
        try b.js(e.verdict.name());
        const said = [_][2][]const u8{ .{ "by", e.by }, .{ "date", e.date }, .{ "said", e.said } };
        for (said) |f| {
            if (f[1].len == 0) continue;
            try b.s(",\"");
            try b.s(f[0]);
            try b.s("\":");
            try b.js(f[1]);
        }
        try b.c('}');
    }
    try b.s("\n]}\n");
    return b.done();
}

/// `[testoor perceive ID]` in a printed line: the ID, or null
pub fn markOf(line: []const u8) ?[]const u8 {
    const open = "[testoor perceive ";
    const at = std.mem.indexOf(u8, line, open) orelse return null;
    const rest = line[at + open.len ..];
    const close = std.mem.indexOfScalar(u8, rest, ']') orelse return null;
    const id = std.mem.trim(u8, rest[0..close], " ");
    if (id.len == 0) return null;
    return id;
}

/// the line with its mark taken out, for the claim's text
pub fn withoutMark(a: Allocator, line: []const u8) ![]const u8 {
    const open = "[testoor perceive ";
    const at = std.mem.indexOf(u8, line, open) orelse return line;
    const close = std.mem.indexOfScalarPos(u8, line, at, ']') orelse return line;
    return std.mem.concat(a, u8, &.{ line[0..at], line[close + 1 ..] });
}

// ── recording a perception ───────────────────────────────────

pub const Record = struct { id: []const u8, verdict: Said, by: []const u8, said: []const u8, date: []const u8, sense: []const u8 = "", artefact: []const u8 = "", act: []const u8 = "", due: []const u8 = "" };

/// The registry with one perception recorded: the entry of that id changed, or a new one at the end. A `yes` or `no`
/// needs who and what they said; an entry made new needs what is to be perceived.
pub fn record(a: Allocator, r: Registry, rec: Record) !Registry {
    if (rec.verdict != .unperceived and (std.mem.trim(u8, rec.by, " ").len == 0 or std.mem.trim(u8, rec.said, " ").len == 0))
        return error.PerceptionWithoutPersonOrWords;
    var out: std.ArrayList(Entry) = .empty;
    var found = false;
    for (r.entries) |e| {
        if (!std.mem.eql(u8, e.id, rec.id)) {
            try out.append(a, e);
            continue;
        }
        found = true;
        var n = e;
        n.verdict = rec.verdict;
        n.by = rec.by;
        n.said = rec.said;
        n.date = rec.date;
        if (rec.sense.len > 0) n.sense = rec.sense;
        if (rec.artefact.len > 0) n.artefact = rec.artefact;
        if (rec.act.len > 0) n.act = rec.act;
        if (rec.due.len > 0) n.due = rec.due;
        try out.append(a, n);
    }
    if (!found) {
        if (rec.artefact.len == 0) return error.NewEntryWithoutArtefact;
        try out.append(a, .{ .id = rec.id, .sense = rec.sense, .artefact = rec.artefact, .act = rec.act, .due = rec.due, .verdict = rec.verdict, .by = rec.by, .date = rec.date, .said = rec.said });
    }
    return .{ .entries = out.items };
}

// ── the court ────────────────────────────────────────────────

pub const Finding = struct { rule: []const u8, subject: []const u8, where: []const u8, message: []const u8 };

/// dates compare as their text, since they are written YYYY-MM-DD
fn before(x: []const u8, y: []const u8) bool {
    return std.mem.order(u8, x, y) == .lt;
}

/// The court's findings over a registry on `today` (YYYY-MM-DD): an entry unperceived past its due date, and a verdict
/// that names no person or no words.
pub fn findings(a: Allocator, r: Registry, today: []const u8) ![]const Finding {
    var out: std.ArrayList(Finding) = .empty;
    for (r.entries) |e| {
        if (e.verdict == .unperceived and e.due.len > 0 and before(e.due, today)) {
            try out.append(a, .{
                .rule = "testoor-unperceived-past-due",
                .subject = e.id,
                .where = e.artefact,
                .message = try std.fmt.allocPrint(a, "{s} was owed a perception by {s} and is still unperceived on {s}: {s}{s}{s}", .{ e.artefact, e.due, today, if (e.act.len > 0) e.act else "perceive it", if (e.sense.len > 0) ", by " else "", e.sense }),
            });
        }
        if (e.verdict != .unperceived and (e.by.len == 0 or e.said.len == 0)) {
            try out.append(a, .{
                .rule = "testoor-perception-unsigned",
                .subject = e.id,
                .where = e.artefact,
                .message = try std.fmt.allocPrint(a, "the verdict {s} names {s}: a perception records who perceived it and what they said", .{ e.verdict.name(), if (e.by.len == 0) "no person" else "no words" }),
            });
        }
    }
    return out.items;
}

/// the court's record: the counts by verdict, each entry's state, and the findings in the rule shape
pub fn courtJson(a: Allocator, r: Registry, file: []const u8, today: []const u8) ![]u8 {
    const fs = try findings(a, r, today);
    var n = [_]usize{ 0, 0, 0 };
    for (r.entries) |e| n[@intFromEnum(e.verdict)] += 1;
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"perception\",\"protocol\":3,\"registry\":");
    try b.js(file);
    try b.s(",\"today\":");
    try b.js(today);
    try b.s(",\"counts\":{\"yes\":");
    try b.int(@intCast(n[0]));
    try b.s(",\"no\":");
    try b.int(@intCast(n[1]));
    try b.s(",\"unperceived\":");
    try b.int(@intCast(n[2]));
    try b.s("},\"findings\":[");
    for (fs, 0..) |f, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"rule\":");
        try b.js(f.rule);
        try b.s(",\"subject\":");
        try b.js(f.subject);
        try b.s(",\"where\":");
        try b.js(f.where);
        try b.s(",\"severity\":\"warning\",\"message\":");
        try b.js(f.message);
        try b.c('}');
    }
    try b.s("]}\n");
    return b.done();
}

// ── tests ────────────────────────────────────────────────────

const sample =
    \\{"testoor":"perceptions","protocol":3,"entries":[
    \\{"id":"voice.formant","sense":"hearing","artefact":"demo/formant_a.wav","act":"listen and say whether it sings","due":"2026-12-01","verdict":"unperceived"},
    \\{"id":"voice.retuned","sense":"hearing","artefact":"demo/retuned.wav","verdict":"yes","by":"the Principal","date":"2026-09-27","said":"the retuned voice is somehow singing"},
    \\{"id":"colour.contrast","sense":"sight","artefact":"site/home.png","verdict":"no","by":"a reader","date":"2026-11-02"}
    \\]}
;

test "a registry read, written one entry a line, and read back the same" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const r = try parse(a, sample);
    try testing.expectEqual(@as(usize, 3), r.entries.len);
    try testing.expectEqual(Said.unperceived, r.get("voice.formant").?.verdict);
    try testing.expectEqual(Said.yes, r.get("voice.retuned").?.verdict);
    try testing.expect(r.get("nothing") == null);
    const w = try write(a, r);
    try testing.expectEqualStrings(w, try write(a, try parse(a, w)));
    try testing.expect(std.mem.indexOf(u8, w, "\n{\"id\":\"voice.retuned\",\"sense\":\"hearing\",\"artefact\":\"demo/retuned.wav\",\"verdict\":\"yes\",\"by\":\"the Principal\",\"date\":\"2026-09-27\",\"said\":\"the retuned voice is somehow singing\"}") != null);
    try testing.expectError(error.UnknownVerdict, parse(a, "{\"entries\":[{\"id\":\"x\",\"verdict\":\"maybe\"}]}"));
    try testing.expectError(error.EntryWithoutId, parse(a, "{\"entries\":[{\"verdict\":\"yes\"}]}"));
}

test "a perception recorded needs a person and their words; a new entry needs its artefact" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const r = try parse(a, sample);
    try testing.expectError(error.PerceptionWithoutPersonOrWords, record(a, r, .{ .id = "voice.formant", .verdict = .yes, .by = "", .said = "it sings", .date = "2026-11-29" }));
    try testing.expectError(error.NewEntryWithoutArtefact, record(a, r, .{ .id = "new.one", .verdict = .unperceived, .by = "", .said = "", .date = "" }));
    const r2 = try record(a, r, .{ .id = "voice.formant", .verdict = .no, .by = "the Principal", .said = "it buzzes, it does not sing", .date = "2026-11-29" });
    const e = r2.get("voice.formant").?;
    try testing.expectEqual(Said.no, e.verdict);
    try testing.expectEqualStrings("demo/formant_a.wav", e.artefact);
    try testing.expectEqualStrings("it buzzes, it does not sing", e.said);
    const r3 = try record(a, r2, .{ .id = "new.one", .verdict = .unperceived, .by = "", .said = "", .date = "", .artefact = "x.png", .sense = "sight" });
    try testing.expectEqual(@as(usize, 4), r3.entries.len);
}

test "the court: an entry unperceived past its due date, and a verdict with no words" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const r = try parse(a, sample);
    try testing.expectEqual(@as(usize, 1), (try findings(a, r, "2026-11-29")).len); // only the unsigned one: not yet due
    const fs = try findings(a, r, "2026-12-02");
    try testing.expectEqual(@as(usize, 2), fs.len);
    try testing.expectEqualStrings("testoor-unperceived-past-due", fs[0].rule);
    try testing.expectEqualStrings("voice.formant", fs[0].subject);
    try testing.expectEqualStrings("testoor-perception-unsigned", fs[1].rule);
    const j = try courtJson(a, r, "p.json", "2026-12-02");
    try testing.expect(std.mem.indexOf(u8, j, "\"counts\":{\"yes\":1,\"no\":1,\"unperceived\":1}") != null);
}

test "the mark a tour prints for a claim a person settles" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    try testing.expectEqualStrings("voice.formant", markOf("  THEN  the formant voice sings  [testoor perceive voice.formant]").?);
    try testing.expect(markOf("  THEN  nothing here  [PASS]") == null);
    try testing.expect(markOf("[testoor perceive ]") == null);
    try testing.expectEqualStrings("  THEN  the formant voice sings  ", try withoutMark(a, "  THEN  the formant voice sings  [testoor perceive voice.formant]"));
}
