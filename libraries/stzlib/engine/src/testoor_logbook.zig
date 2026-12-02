//! Testoor core -- the logbook: one tour as JSON and as the line a terminal shows, one run as
//! JSON, prose and an exit code. A port of `_TravRunJson`, `_TravRunProse` and the run half of
//! `stzTraveller` in the Ring reference. Key order is the reference's (`TestoorLogbookKeys()`),
//! strings carry the five escapes the reference writes and no more, and numbers print as Ring
//! prints them (whole values bare, others with two decimals).
//!
//! The exit code is the RUNNER'S, never a tour's: 0 when every stop is kept or unperceived,
//! 1 when a stop diverged, a tour did not start, broke, hung, could not be read or is flaky,
//! 2 when the runner itself refused. Unjudged is reported and is not counted against.
//! `owned` and `run` are two figures and are never summed.

const std = @import("std");
const Allocator = std.mem.Allocator;
const T = @import("testoor_text.zig");
const V = @import("testoor_verdict.zig");
const Ev = @import("testoor_evidence.zig");
const Ld = @import("testoor_ladder.zig");
const Pr = @import("testoor_property.zig");

const Buf = T.Buf;

fn eq(a: []const u8, b: []const u8) bool {
    return std.mem.eql(u8, a, b);
}

fn seedJson(b: *Buf, run: V.Run) !void {
    if (run.seed) |s| {
        if (s >= 0) return b.num(s);
    }
    try b.s("null");
}

/// the tour as the logbook writes it
/// `--values`: a claim that diverged carries the two results its test printed under it, in the record and in the prose.
/// Off by default, so a record of before is written as it was (Rule 0)
pub var write_values: bool = false;

fn hasValues(cl: V.Claim) bool {
    return write_values and cl.state == .diverged and !std.mem.eql(u8, cl.kind, "promise") and (cl.want.len > 0 or cl.got.len > 0);
}

pub fn tourJson(b: *Buf, t: V.Tour) !void {
    return tourJsonDetail(b, t, false);
}

/// `detail` adds, to each stop, the milliseconds it opened and closed at (-1 when it never
/// did): what the Ring runner's record holds beside the logbook's own fields. The logbook
/// itself never carries them, so the golden bytes are the bytes of `detail = false`.
pub fn tourJsonDetail(b: *Buf, t: V.Tour, detail: bool) !void {
    return tourJsonIn(b, t, detail, false);
}

/// TESTOOR-NAMED-01 (b), the author's ruling of 2026-11-08: in a protocol 3 logbook a tour's MENTION of a node is
/// written `mentioned`, because `named` there is the ladder's grade 0 (the graph holds the node). Protocol 2 keeps `named`.
/// TESTOOR-OBSERVED-01, decided for the author under his delegation of 2026-12-02: the run's COUNT of the graph's nodes the
/// tours ran is written `reached` in a protocol 3 logbook (its `graph` figures and its prose line), because `observed` there
/// is the ladder's grade 1, printed on the next line. A tour's node row keeps `"evidence":"observed"`: the grade is named
/// after that evidence. Protocol 2 keeps `observed` everywhere.
fn mentionWord(word: []const u8, v3: bool) []const u8 {
    return if (v3 and eq(word, "named")) "mentioned" else word;
}

fn tourJsonIn(b: *Buf, t: V.Tour, detail: bool, v3: bool) !void {
    const r = t.run;
    try b.s("{\"file\":");
    try b.js(t.file);
    try b.s(",\"dialect\":");
    try b.js(t.dialect);
    try b.s(",\"state\":");
    try b.js(r.state.name());
    try b.s(",\"end\":");
    try b.js(r.end);
    try b.s(",\"exit\":");
    try b.int(r.exit);
    try b.s(",\"wall_ms\":");
    try b.num(r.wall_ms);
    // TESTOOR-COLD-DEADLINE-01: when the first output arrived, written only when the walk measured one
    if (r.first_output_ms) |f| {
        try b.s(",\"first_output_ms\":");
        try b.num(f);
    }
    try b.s(",\"seed\":");
    try seedJson(b, r);
    try b.s(",\"flaky\":");
    try b.s(if (t.flaky) "1" else "0");
    try b.s(",\"weather\":[");
    for (t.weather, 0..) |w, k| {
        if (k > 0) try b.c(',');
        try b.js(w);
    }
    try b.c(']');
    // rung 4 of TESTOOR_ON_HARO.md: what the tour said it controls, written only beside the functions it reached
    if (t.nodes.len > 0 and (t.controls.clock.len > 0 or t.controls.seed)) {
        try b.s(",\"controls\":{\"clock\":");
        if (t.controls.clock.len > 0) try b.js(t.controls.clock) else try b.s("null");
        try b.s(",\"seed\":");
        try b.s(if (t.controls.seed) "1" else "0");
        try b.c('}');
    }
    try b.s(",\"kept\":");
    try b.int(r.kept);
    try b.s(",\"diverged\":");
    try b.int(r.diverged);
    try b.s(",\"unreached\":");
    try b.int(r.unreached);
    try b.s(",\"unjudged\":");
    try b.int(r.unjudged);
    // TR6: written only when a claim waits on a person, so a logbook of before is written as it was
    if (r.unperceived > 0) {
        try b.s(",\"unperceived\":");
        try b.int(r.unperceived);
    }
    try b.s(",\"stops\":[");
    for (r.stops, 0..) |st, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"title\":");
        try b.js(st.title);
        try b.s(",\"line\":");
        try b.int(st.line);
        try b.s(",\"state\":");
        try b.js(st.state.name());
        try b.s(",\"wall_ms\":");
        try b.num(st.wall_ms);
        try b.s(",\"seed\":");
        try seedJson(b, r);
        try b.s(",\"claims\":[");
        for (st.claims.items, 0..) |cl, m| {
            if (m > 0) try b.c(',');
            try b.s("{\"claim\":");
            try b.js(cl.claim);
            try b.s(",\"kind\":");
            try b.js(cl.kind);
            try b.s(",\"line\":");
            try b.int(cl.line);
            try b.s(",\"state\":");
            try b.js(cl.state.name());
            if (hasValues(cl)) {
                try b.s(",\"expected\":");
                try b.js(cl.want);
                try b.s(",\"got\":");
                try b.js(cl.got);
            }
            // TR6: who perceived it and what they said, only on a claim a person settles
            if (cl.perceived) |p| {
                try b.s(",\"perceive\":{\"id\":");
                try b.js(p.id);
                if (p.by.len > 0) {
                    try b.s(",\"by\":");
                    try b.js(p.by);
                }
                if (p.date.len > 0) {
                    try b.s(",\"date\":");
                    try b.js(p.date);
                }
                if (p.said.len > 0) {
                    try b.s(",\"said\":");
                    try b.js(p.said);
                }
                try b.c('}');
            }
            try b.c('}');
        }
        try b.c(']');
        if (detail) {
            try b.s(",\"opened_ms\":");
            try b.int(if (st.opened < 0) -1 else @as(i64, @intFromFloat(@round(st.opened * 1000.0))));
            try b.s(",\"closed_ms\":");
            try b.int(if (st.closed < 0) -1 else @as(i64, @intFromFloat(@round(st.closed * 1000.0))));
        }
        try b.c('}');
    }
    try b.s("],\"routes\":[");
    for (t.routes, 0..) |rt, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"item\":");
        try b.js(rt.item);
        try b.s(",\"stop\":");
        try b.js(rt.stop);
        try b.s(",\"line\":");
        try b.int(rt.line);
        try b.c('}');
    }
    try b.c(']');
    // protocol 2: a key appears only when it has something to say
    if (t.nodes.len > 0) {
        try b.s(",\"nodes\":[");
        for (t.nodes, 0..) |nd, k| {
            if (k > 0) try b.c(',');
            try b.s("{\"id\":");
            try b.js(nd.id);
            try b.s(",\"evidence\":");
            try b.js(mentionWord(nd.evidence, v3));
            try b.s(",\"hits\":");
            try b.int(nd.hits);
            try b.c('}');
        }
        try b.c(']');
    }
    // protocol 3 (V2): the property lines the tour printed, in the core's key order
    if (t.properties.len > 0) {
        try b.s(",\"properties\":[");
        for (t.properties, 0..) |pr, k| {
            if (k > 0) try b.c(',');
            try Pr.writeRecord(b, pr);
        }
        try b.c(']');
    }
    try b.c('}');
}

fn isTrouble(end: []const u8) bool {
    return eq(end, "not-started") or eq(end, "broke") or eq(end, "hung") or eq(end, "unreadable");
}

/// the line a terminal shows for one tour
pub fn tourProse(b: *Buf, t: V.Tour) !void {
    const r = t.run;
    const a = b.a;
    var tag: []const u8 = try T.upperAscii(a, r.state.name());
    if (isTrouble(r.end)) tag = try T.upperAscii(a, r.end);
    try b.s(tag);
    var pad = tag.len;
    while (pad < 11) : (pad += 1) try b.c(' ');
    try b.c(' ');
    try b.s(t.file);
    try b.s("  ");
    try b.int(@intCast(r.stops.len));
    try b.s(" stops: ");
    try b.int(r.kept);
    try b.s(" kept");
    if (r.diverged > 0) {
        try b.s(", ");
        try b.int(r.diverged);
        try b.s(" diverged");
    }
    if (r.unreached > 0) {
        try b.s(", ");
        try b.int(r.unreached);
        try b.s(" unreached");
    }
    if (r.unjudged > 0) {
        try b.s(", ");
        try b.int(r.unjudged);
        try b.s(" unjudged");
    }
    if (r.unperceived > 0) {
        try b.s(", ");
        try b.int(r.unperceived);
        try b.s(" unperceived");
    }
    if (t.flaky) try b.s("  FLAKY");
    // the seed is printed when something FAILED -- a diverged or unreached claim, a tour that
    // did not finish, or a flaky one -- because that is the run somebody will want to walk
    // again. An unjudged claim is not a failure.
    const failed = r.diverged > 0 or r.unreached > 0 or t.flaky or (!eq(r.end, "finished") and !eq(r.end, "finished-timed"));
    if (failed) {
        if (r.seed) |s| {
            if (s >= 0) {
                try b.s("  seed ");
                try b.num(s);
            }
        }
    }
    try b.s("  (");
    try b.num(r.wall_ms / 1000.0);
    try b.s(" s");
    if (eq(r.end, "finished-timed")) try b.s(", finished, timed");
    // a start of 10 s or more is named: a warm haro.exe start measured 0.3 to 1.4 s, a cold image of the library 20 s
    // to 11 minutes, so the line says why the tour was slow (TESTOOR-COLD-DEADLINE-01)
    if (r.first_output_ms) |f| {
        if (f >= 10000) {
            try b.s(", first output at ");
            try b.num(f / 1000.0);
            try b.s(" s");
        }
    }
    try b.c(')');
    for (r.stops) |st| {
        if (st.state == .kept) continue;
        try b.s("\n    ");
        try b.s(st.state.name());
        try b.s("  ");
        try b.s(st.title);
        try b.s("  (");
        try b.num(st.wall_ms / 1000.0);
        try b.s(" s)");
        for (st.claims.items) |cl| {
            if (cl.state == .kept) continue;
            try b.s("\n        ");
            try b.s(cl.state.name());
            try b.s("  ");
            try b.s(cl.claim);
            if (hasValues(cl)) {
                try b.s("\n            expected: ");
                try b.s(cl.want);
                try b.s("\n            got:      ");
                try b.s(cl.got);
            }
        }
    }
    // protocol 3 (V2): a property that did not hold shows its counterexample, shrunk, and the seed that replays it
    for (t.properties) |pr| {
        if (pr.held) continue;
        try b.c('\n');
        try Pr.writeCounterexample(b, pr);
    }
}

// ── one run ──────────────────────────────────────────────────

pub const Settings = struct {
    by: []const u8 = "shell",
    root: []const u8 = "",
    topic: []const u8 = "",
    subject: []const u8 = "",
    refusal: []const u8 = "",
    seed: f64 = -1,
    repeat: f64 = 1,
    /// the tour's deadline, counted from the child's first output (testoor_walk.zig, TWO DEADLINES)
    timeout_ms: f64 = 120000,
    /// the deadline for that first output, counted from the child's start; 0 is the tour's deadline
    start_ms: f64 = 0,
    skipped: []const []const u8 = &.{},
    topics_skipped: []const []const u8 = &.{},
    /// protocol 2: the graph the run was walked against, when it had one
    graph: ?GraphSettings = null,
    /// the run's wall time when the runner knows it: the sum of EVERY walk, repeats included. Without it
    /// the sum of the tours' own, which is what a run rebuilt from judged tours has
    wall_ms: ?f64 = null,
    /// protocol 2: the floor of evidence a gate demands of this run (testoor_evidence.zig)
    evidence: ?Ev.Settings = null,
    /// protocol 3 (V1): write the evidence ladder, each node's highest grade (testoor_ladder.zig). Asked for,
    /// never assumed, so a run that does not ask writes protocol 2's bytes
    ladder: bool = false,
    /// protocol 3 (V4): the impact set a floor's `min_grade` is judged over, as the core's impact record gave it
    impact: ?Ev.ImpactSet = null,
};

/// what the runner knows of its graph; `named` and `observed` are counted from the tours
pub const GraphSettings = struct { complete: bool = true, why: []const u8 = "", owned: i64 = 0 };

pub const Figures = struct { named: i64 = 0, observed: i64 = 0 };

/// Distinct nodes by their strongest evidence across the tours: a node is counted once, as
/// observed if any tour observed it and as named otherwise. Never summed, never a percentage.
pub fn graphFigures(a: Allocator, tours: []const V.Tour) !Figures {
    var m: std.StringHashMapUnmanaged(bool) = .empty;
    for (tours) |t| {
        for (t.nodes) |n| {
            const obs = eq(n.evidence, "observed");
            const gop = try m.getOrPut(a, n.id);
            if (!gop.found_existing) {
                gop.value_ptr.* = obs;
            } else if (obs) {
                gop.value_ptr.* = true;
            }
        }
    }
    var f = Figures{};
    var it = m.valueIterator();
    while (it.next()) |v| {
        if (v.*) f.observed += 1 else f.named += 1;
    }
    return f;
}

fn isProtocol2(st: Settings, tours: []const V.Tour) bool {
    if (st.graph != null or st.evidence != null) return true;
    for (tours) |t| if (t.nodes.len > 0) return true;
    return false;
}

/// the version a run's logbook says it is: the highest version of any key it carries, and none for 1
fn protocolOf(st: Settings, tours: []const V.Tour) u8 {
    if (st.ladder) return 3;
    for (tours) |t| if (t.properties.len > 0) return 3;
    if (st.evidence) |ev| if (ev.floor.min_grade != null) return 3;
    if (isProtocol2(st, tours)) return 2;
    return 1;
}

fn graphOwned(st: Settings) ?i64 {
    return if (st.graph) |g| g.owned else null;
}

pub const Counts = struct {
    kept: i64 = 0,
    diverged: i64 = 0,
    unreached: i64 = 0,
    unjudged: i64 = 0,
    unperceived: i64 = 0,
    finished: i64 = 0,
    finished_timed: i64 = 0,
    not_started: i64 = 0,
    broke: i64 = 0,
    hung: i64 = 0,
    unreadable: i64 = 0,
    flaky: i64 = 0,
    owned: i64 = 0,
    run: i64 = 0,
    wall_ms: f64 = 0,
};

/// owned is every tour in scope, run is every tour whose child was started
pub fn counts(tours: []const V.Tour) Counts {
    var c = Counts{};
    for (tours) |t| {
        const r = t.run;
        c.owned += 1;
        if (!eq(r.end, "unreadable")) c.run += 1;
        c.wall_ms += r.wall_ms;
        if (t.flaky) c.flaky += 1;
        c.kept += r.kept;
        c.diverged += r.diverged;
        c.unreached += r.unreached;
        c.unjudged += r.unjudged;
        c.unperceived += r.unperceived;
        if (eq(r.end, "finished")) c.finished += 1;
        if (eq(r.end, "finished-timed")) c.finished_timed += 1;
        if (eq(r.end, "not-started")) c.not_started += 1;
        if (eq(r.end, "broke")) c.broke += 1;
        if (eq(r.end, "hung")) c.hung += 1;
        if (eq(r.end, "unreadable")) c.unreadable += 1;
    }
    return c;
}

/// THE RUNNER'S exit code
pub fn exitCode(st: Settings, tours: []const V.Tour) i64 {
    if (st.refusal.len != 0) return 2;
    for (tours) |t| {
        if (t.flaky) return 1;
        if (t.run.diverged > 0) return 1;
        if (isTrouble(t.run.end)) return 1;
    }
    // a gate's floor of evidence that the walk did not meet: the run exits 1, which a gate reads as a refusal
    if (st.evidence) |ev| {
        var arena = std.heap.ArenaAllocator.init(std.heap.page_allocator);
        defer arena.deinit();
        const a = arena.allocator();
        const v = Ev.countsFor(a, ev, tours, st.impact) catch return 1;
        const j = Ev.judge(a, ev, v) catch return 1;
        if (!j.met) return 1;
    }
    return 0;
}

fn strList(b: *Buf, items: []const []const u8) !void {
    for (items, 0..) |s, k| {
        if (k > 0) try b.c(',');
        try b.js(s);
    }
}

pub fn runJson(b: *Buf, st: Settings, tours: []const V.Tour) !void {
    const c = counts(tours);
    try b.s("{\"testoor\":\"logbook\",\"kind\":\"run\"");
    const pv = protocolOf(st, tours);
    const v3 = pv == 3;
    if (pv > 1) {
        try b.s(",\"protocol\":");
        try b.int(pv);
    }
    try b.s(",\"by\":");
    try b.js(st.by);
    try b.s(",\"root\":");
    try b.js(st.root);
    try b.s(",\"topic\":");
    try b.js(st.topic);
    try b.s(",\"subject\":");
    try b.js(st.subject);
    try b.s(",\"refusal\":");
    try b.js(st.refusal);
    try b.s(",\"exit\":");
    try b.int(exitCode(st, tours));
    try b.s(",\"owned\":");
    try b.int(c.owned);
    try b.s(",\"run\":");
    try b.int(c.run);
    try b.s(",\"wall_ms\":");
    try b.num(st.wall_ms orelse c.wall_ms);
    try b.s(",\"timeout_ms\":");
    try b.num(st.timeout_ms);
    // written only when a start deadline was set, so a logbook of a run that set none keeps its bytes
    if (st.start_ms > 0) {
        try b.s(",\"start_ms\":");
        try b.num(st.start_ms);
    }
    try b.s(",\"seed\":");
    try b.num(st.seed);
    try b.s(",\"repeat\":");
    try b.num(st.repeat);
    try b.s(",\"flaky\":");
    try b.int(c.flaky);
    try b.s(",\"claims\":{\"kept\":");
    try b.int(c.kept);
    try b.s(",\"diverged\":");
    try b.int(c.diverged);
    try b.s(",\"unreached\":");
    try b.int(c.unreached);
    try b.s(",\"unjudged\":");
    try b.int(c.unjudged);
    // TR6: only when a claim waits on a person, so a logbook of before is written as it was
    if (c.unperceived > 0) {
        try b.s(",\"unperceived\":");
        try b.int(c.unperceived);
    }
    try b.c('}');
    if (st.graph) |g| {
        const f = try graphFigures(b.a, tours);
        try b.s(",\"graph\":{\"complete\":");
        try b.s(if (g.complete) "true" else "false");
        if (!g.complete) {
            try b.s(",\"why\":");
            try b.js(g.why);
        }
        try b.s(",\"owned\":");
        try b.int(g.owned);
        try b.s(if (v3) ",\"mentioned\":" else ",\"named\":");
        try b.int(f.named);
        try b.s(if (v3) ",\"reached\":" else ",\"observed\":");
        try b.int(f.observed);
        try b.c('}');
    }
    if (st.ladder) {
        try b.s(",\"ladder\":");
        try Ld.writeJson(b, try Ld.build(b.a, tours), graphOwned(st));
    }
    if (st.evidence) |ev| {
        try b.s(",\"evidence\":");
        try Ev.writeJson(b, ev, try Ev.judge(b.a, ev, try Ev.countsFor(b.a, ev, tours, st.impact)));
    }
    try b.s(",\"tours_by_end\":{\"finished\":");
    try b.int(c.finished);
    try b.s(",\"finished-timed\":");
    try b.int(c.finished_timed);
    try b.s(",\"not-started\":");
    try b.int(c.not_started);
    try b.s(",\"broke\":");
    try b.int(c.broke);
    try b.s(",\"hung\":");
    try b.int(c.hung);
    try b.s(",\"unreadable\":");
    try b.int(c.unreadable);
    try b.s("},\"skipped\":[");
    try strList(b, st.skipped);
    try b.s("],\"topics_skipped\":[");
    try strList(b, st.topics_skipped);
    try b.s("],\"tours\":[");
    for (tours, 0..) |t, k| {
        if (k > 0) try b.c(',');
        try tourJsonIn(b, t, false, v3);
    }
    try b.s("]}");
}

pub fn summary(b: *Buf, st: Settings, tours: []const V.Tour) !void {
    if (st.refusal.len != 0) {
        try b.s("REFUSED: ");
        try b.s(st.refusal);
        try b.s("\nexit 2");
        return;
    }
    const c = counts(tours);
    try b.s("owned ");
    try b.int(c.owned);
    try b.s(" tours, run ");
    try b.int(c.run);
    try b.s(" (two figures, never summed)\n  claims: ");
    try b.int(c.kept);
    try b.s(" kept, ");
    try b.int(c.diverged);
    try b.s(" diverged, ");
    try b.int(c.unreached);
    try b.s(" unreached, ");
    try b.int(c.unjudged);
    try b.s(" unjudged");
    if (c.unperceived > 0) {
        try b.s(", ");
        try b.int(c.unperceived);
        try b.s(" unperceived");
    }
    if (st.graph) |g| {
        const f = try graphFigures(b.a, tours);
        try b.s("\n  graph: ");
        try b.int(g.owned);
        try b.s(" owned, ");
        try b.int(f.named);
        try b.s(if (protocolOf(st, tours) == 3) " mentioned, " else " named, ");
        try b.int(f.observed);
        try b.s(if (protocolOf(st, tours) == 3) " reached (three figures, never summed)" else " observed (three figures, never summed)");
        if (!g.complete) {
            try b.s("\n  graph incomplete: ");
            try b.s(g.why);
            try b.s("; a selection from it takes every tour");
        }
    }
    if (st.ladder) {
        try b.s("\n  ");
        try Ld.writeProse(b, try Ld.build(b.a, tours), graphOwned(st));
    }
    if (st.evidence) |ev| {
        try b.c('\n');
        try Ev.writeProse(b, ev, try Ev.judge(b.a, ev, try Ev.countsFor(b.a, ev, tours, st.impact)));
    }
    try b.s("\n  tours: ");
    try b.int(c.finished);
    try b.s(" finished, ");
    try b.int(c.finished_timed);
    try b.s(" finished-timed, ");
    try b.int(c.not_started);
    try b.s(" not-started, ");
    try b.int(c.broke);
    try b.s(" broke, ");
    try b.int(c.hung);
    try b.s(" hung, ");
    try b.int(c.unreadable);
    try b.s(" unreadable\n  wall: ");
    try b.num((st.wall_ms orelse c.wall_ms) / 1000.0);
    try b.s(" s, by ");
    try b.s(st.by);
    try b.s("\n  skipped by name: ");
    try b.int(@intCast(st.skipped.len));
    for (st.skipped) |s| {
        try b.s("\n    ");
        try b.s(s);
    }
    if (st.topics_skipped.len > 0) {
        try b.s("\n  topics not walked (--topic ");
        try b.s(st.topic);
        try b.s("): ");
        try b.int(@intCast(st.topics_skipped.len));
        for (st.topics_skipped) |s| {
            try b.s("\n    ");
            try b.s(s);
        }
    }
    try b.s("\nexit ");
    try b.int(exitCode(st, tours));
}

/// what a terminal shows: one line per tour, then the summary
pub fn runProse(b: *Buf, st: Settings, tours: []const V.Tour) !void {
    for (tours) |t| {
        try tourProse(b, t);
        try b.c('\n');
    }
    try summary(b, st, tours);
}

test "--values: a claim that diverged carries the two results its test printed, written only when asked" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const claims = [_]V.RClaim{.{ .line = 5, .kind = "sees", .claim = "the largest is 6", .want = "" }};
    const stops = [_]V.RStop{.{ .title = "Prices", .line = 4, .claims = &claims }};
    const rec = V.Record{ .file = "t.haro", .dialect = "narrated", .asserts = 1, .stops = &stops, .routes = &.{} };
    const lines = [_]V.Line{
        .{ .text = "SCENARIO: Prices", .at = 0 },
        .{ .text = "  THEN  the largest is 6  [FAIL]", .at = 1 },
        .{ .text = "    expected: 6", .at = 2 },
        .{ .text = "    got:      10", .at = 3 },
    };
    const run = try V.judgeOnly(a, rec, &lines, "finished", 0, 0, "THEN ", null);
    const cl = run.stops[0].claims.items[0];
    try std.testing.expectEqualStrings("6", cl.want);
    try std.testing.expectEqualStrings("10", cl.got);
    write_values = false;
    try std.testing.expect(!hasValues(cl));
    write_values = true;
    defer write_values = false;
    try std.testing.expect(hasValues(cl));
}
