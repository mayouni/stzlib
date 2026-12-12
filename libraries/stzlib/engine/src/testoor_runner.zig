//! Testoor core -- THE RUNNER (roadmap P3.5): a manifest of tours in, the logbook out, with no Ring
//! virtual machine anywhere. It is what a program that is not Ring (the `stz` command line, a Haro
//! program, a continuous-integration step) calls as a CHILD, the way Central ruled the stz CLI would
//! call Testoor's runner: it reads a manifest, walks each tour (testoor_walk.zig), judges each walk
//! (testoor_verdict.zig), and writes the run (testoor_logbook.zig) as JSON or as prose, with the
//! exit code of the Ring runner: 0 when every stop is kept or unperceived, 1 when a stop diverged, a
//! tour did not start, broke, hung, could not be read or is flaky, 2 when the runner itself refused.
//!
//! WHAT THE RUNNER DOES NOT DO is read a source file into a tour record: that is the FACE's work
//! (TESTOOR_ZIG_CORE.md section 1), and a manifest is what a face hands over -- for each tour the
//! record it read (the golden `record.json`), the argv that launches it, the folder to launch it
//! from, and its ending rules as data. A tour with no record is a self-describing one (it prints
//! `[testoor stop ...]`, `[testoor ok ...]`) and is judged from what it says.
//!
//! The manifest, one JSON document:
//!   {"run":{"by","root","topic","subject","seed","repeat","timeout_ms","start_ms","refusal"},
//!    "skipped":[..],"topics_skipped":[..],
//!    "tours":[{"file","cwd","argv":[..],"env":{..},"readable":1,"record":{..},
//!              "face":{"ignore":"","endings":[[text,ending],..]}}]}
//! `{seed}` in an argv element is replaced by the run's seed (drawn from the clock when none is given),
//! as the Ring runner does for a face's launch template.
//!
//! Imports no Ring.

const std = @import("std");
const Allocator = std.mem.Allocator;
const T = @import("testoor_text.zig");
const Pc = @import("testoor_perception.zig");
const J = @import("testoor_json.zig");
const V = @import("testoor_verdict.zig");
const L = @import("testoor_logbook.zig");
const W = @import("testoor_walk.zig");
const K = @import("testoor_clock.zig");
const Ev = @import("testoor_evidence.zig");
const Rd = @import("testoor_reader.zig");
const G = @import("testoor_graph.zig");

pub const TourSpec = struct {
    file: []const u8,
    cwd: ?[]const u8 = null,
    argv: []const []const u8 = &.{},
    env: []const W.Env = &.{},
    /// false: the face could not read it, or has no way to launch it; it is named, not guessed, and not run
    readable: bool = true,
    record: V.Record,
    face: V.Face = .{},
    /// protocol 2: the names the tour's source calls, read by its face; a node of the run's graph it names and never
    /// reached is `named` (in a protocol 3 logbook, `mentioned`)
    names: []const []const u8 = &.{},
    /// TR6: the registry its claims marked `[testoor perceive ID]` are judged by
    perceptions: ?*const Pc.Registry = null,
};

pub const Manifest = struct {
    settings: L.Settings = .{},
    tours: []const TourSpec = &.{},
    /// protocol 2: the program's graph, when the run was asked to walk against one (`--graph`)
    graph: ?G.Graph = null,
};

pub const Result = struct {
    settings: L.Settings,
    tours: []V.Tour,
};

fn firstThree(s: []const u8) []const u8 {
    return s[0..@min(3, s.len)];
}

/// What a walk read, in one line, so two walks of one tour can be compared: the state and the ending,
/// then the first three letters of every claim's state. The Ring runner's `_TravSignature`.
pub fn signature(a: Allocator, t: V.Tour) ![]u8 {
    var b = T.Buf.init(a);
    try b.s(t.run.state.name());
    try b.c('/');
    try b.s(t.run.end);
    for (t.run.stops) |st| {
        for (st.claims.items) |cl| {
            try b.c(',');
            try b.s(firstThree(cl.state.name()));
        }
    }
    return b.done();
}

/// argv with `{seed}` replaced by the seed as Ring prints it
pub fn seedArgv(a: Allocator, argv: []const []const u8, seed: f64) ![]const []const u8 {
    const sd = try T.fmtNum(a, seed);
    const out = try a.alloc([]const u8, argv.len);
    for (argv, 0..) |s, i| out[i] = try T.replaceAll(a, s, "{seed}", sd);
    return out;
}

/// THE SIDE FILE (TESTOOR_PROTOCOL_3.md 6.8): a file of its own for each walk, named to the tour and every process it
/// starts by the variable TESTOOR_NODES. A node line written there is the tour's, as if printed: a probed codebase writes
/// its functions' first calls there (testoor_probe.zig), so none of them passes through the output a tour is judged by,
/// and a child process a tour started adds its own. A walk that writes nothing leaves no file.
pub const side_var = "TESTOOR_NODES";

var side_count = std.atomic.Value(u64).init(0);

fn sidePath(a: Allocator) ![]u8 {
    const dir = std.process.getEnvVarOwned(a, "TEMP") catch std.process.getEnvVarOwned(a, "TMPDIR") catch try a.dupe(u8, "/tmp");
    const n = side_count.fetchAdd(1, .monotonic);
    return std.fmt.allocPrint(a, "{s}/testoor-nodes-{x}-{d}.txt", .{ dir, std.crypto.random.int(u64), n });
}

/// ONE walk of ONE tour, judged: the tour as the logbook writes it
pub fn walkOnce(a: Allocator, ts: TourSpec, seed: f64, timeout_ms: f64, start_ms: f64, graph: ?G.Graph) !V.Tour {
    return (try walkOnceSaid(a, ts, seed, timeout_ms, start_ms, graph)).tour;
}

/// a walk judged, and what the child printed on its error stream and on its output: the judge keeps neither whole, and a
/// caller that must tell whose error ended a tour reads them (testoor_mutant.zig: an error in the mutant's own call)
pub const Said = struct { tour: V.Tour, stderr: []const u8 = "", lines: []const V.Line = &.{} };

/// the variable that gives every tour the run's seed
pub const seed_var = "TESTOOR_SEED";

pub fn walkOnceSaid(a: Allocator, ts: TourSpec, seed: f64, timeout_ms: f64, start_ms: f64, graph: ?G.Graph) !Said {
    if (!ts.readable or ts.argv.len == 0) {
        return .{ .tour = try V.verdict(a, ts.record, &.{}, .{ .exit = -1, .hung = false, .stderr = "", .wall_ms = 0, .seed = null, .unreadable = true, .face = ts.face, .graph = graph, .names = ts.names, .perceptions = ts.perceptions }) };
    }
    const side = try sidePath(a);
    var env: std.ArrayList(W.Env) = .empty;
    try env.appendSlice(a, ts.env);
    try env.append(a, .{ .key = side_var, .value = side });
    // the run's seed, for a tour that has no `{seed}` among its arguments (a Haro tour is started as `haro FILE`): a tour
    // that makes random choices seeds itself with it, and a record that keeps the seed can then make the same run again
    try env.append(a, .{ .key = seed_var, .value = try T.fmtNum(a, seed) });
    const w = try W.walk(a, .{ .argv = try seedArgv(a, ts.argv, seed), .cwd = ts.cwd, .env = env.items, .timeout_ms = timeout_ms, .start_ms = start_ms });
    const side_text = std.fs.cwd().readFileAlloc(a, side, 256 * 1024 * 1024) catch "";
    std.fs.cwd().deleteFile(side) catch {};
    return .{ .stderr = w.stderr, .lines = w.lines, .tour = try V.verdict(a, ts.record, w.lines, .{
        .exit = w.exit,
        .hung = w.hung,
        .stderr = w.stderr,
        .wall_ms = w.wall_ms,
        .seed = seed,
        .unreadable = false,
        .face = ts.face,
        .first_output_ms = w.first_output_ms,
        .graph = graph,
        .names = ts.names,
        .side = side_text,
        .perceptions = ts.perceptions,
    }) };
}

pub const OnTour = *const fn (V.Tour) void;

// ── P3.6: tours found under a folder, read by the Haro face ──────────

fn lessThan(_: void, x: []const u8, y: []const u8) bool {
    return std.mem.lessThan(u8, x, y);
}

/// The tours under `root`: files whose name ends with `suffix`, in any folder below it, sorted. A file or a folder whose
/// name begins with `_` or `.` is not a tour (measurement scripts, planted fixtures, data), so it is never walked.
pub fn discover(a: Allocator, root: []const u8, suffix: []const u8) ![]const []const u8 {
    var dir = try std.fs.cwd().openDir(root, .{ .iterate = true });
    defer dir.close();
    var walker = try dir.walk(a);
    defer walker.deinit();
    var out: std.ArrayList([]const u8) = .empty;
    while (try walker.next()) |e| {
        if (e.kind != .file) continue;
        if (!std.mem.endsWith(u8, e.basename, suffix)) continue;
        var hidden = false;
        var parts = std.mem.tokenizeAny(u8, e.path, "/\\");
        while (parts.next()) |part| {
            if (part.len > 0 and (part[0] == '_' or part[0] == '.')) hidden = true;
        }
        if (hidden) continue;
        const rel = try a.dupe(u8, e.path);
        for (rel) |*ch| if (ch.* == '\\') {
            ch.* = '/';
        };
        try out.append(a, rel);
    }
    std.mem.sort([]const u8, out.items, {}, lessThan);
    return out.items;
}

/// One `.haro` tour as the native runner walks it: read by the Haro face, launched as `<haro> <file>` from the tour's
/// own folder (a guard loads the library by a path relative to it), its endings the Haro face's. A file that cannot be
/// read is named and not walked.
pub fn haroTour(a: Allocator, root: []const u8, rel: []const u8, program: []const u8) !TourSpec {
    const path = try std.fmt.allocPrint(a, "{s}/{s}", .{ std.mem.trimRight(u8, root, "/\\"), rel });
    const text = std.fs.cwd().readFileAlloc(a, path, 64 * 1024 * 1024) catch {
        return .{ .file = path, .readable = false, .record = .{ .file = path, .dialect = "unknown", .asserts = 0, .stops = &.{}, .routes = &.{} }, .face = Rd.face };
    };
    const rd = try Rd.readHaro(a, path, text);
    const argv = try a.alloc([]const u8, 2);
    argv[0] = program;
    argv[1] = std.fs.path.basename(path);
    return .{ .file = path, .cwd = std.fs.path.dirname(path) orelse ".", .argv = argv, .record = rd.record, .face = Rd.face, .names = try Rd.namesOf(a, text) };
}

/// Walk every tour of the manifest, each once and, when `repeat` asks for more, again with the same
/// seed: a tour whose verdict differs between its walks is FLAKY, and the walk that differed is the
/// proof. The run's wall time is the sum of every walk's, repeats included, as the Ring runner's is.
pub fn run(a: Allocator, m: Manifest, on_tour: ?OnTour) !Result {
    var st = m.settings;
    if (st.refusal.len != 0) return .{ .settings = st, .tours = &.{} };
    if (st.seed < 0) st.seed = K.World.draw(@floatFromInt(@as(i64, @intCast(@mod(std.time.milliTimestamp(), 1_000_000_000)))));
    const repeat: usize = if (st.repeat < 1) 1 else @intFromFloat(@min(st.repeat, 1000));
    var tours: std.ArrayList(V.Tour) = .empty;
    var wall: f64 = 0;
    for (m.tours) |ts| {
        var first = try walkOnce(a, ts, st.seed, st.timeout_ms, st.start_ms, m.graph);
        wall += first.run.wall_ms;
        if (ts.readable and ts.argv.len > 0) {
            const sig = try signature(a, first);
            var k: usize = 2;
            while (k <= repeat) : (k += 1) {
                const again = try walkOnce(a, ts, st.seed, st.timeout_ms, st.start_ms, m.graph);
                wall += again.run.wall_ms;
                if (!std.mem.eql(u8, sig, try signature(a, again))) {
                    first.flaky = true;
                    break;
                }
            }
        }
        if (on_tour) |f| f(first);
        try tours.append(a, first);
    }
    st.wall_ms = wall;
    return .{ .settings = st, .tours = tours.items };
}

// ── the manifest, read ───────────────────────────────────────

fn strings(a: Allocator, v: ?J.Value) ![]const []const u8 {
    var out: std.ArrayList([]const u8) = .empty;
    if (v) |x| for (x.items()) |s| try out.append(a, s.str_());
    return out.items;
}

fn faceFrom(a: Allocator, v: ?J.Value) !V.Face {
    var f = V.Face{};
    const fv = v orelse return f;
    if (fv.get("ignore")) |x| f.ignore = x.str_();
    var endings: std.ArrayList(V.Ending) = .empty;
    if (fv.get("endings")) |ev| {
        for (ev.items()) |e| {
            const pair = e.items();
            if (pair.len >= 2) try endings.append(a, .{ .text = pair[0].str_(), .ending = pair[1].str_() });
        }
    }
    f.endings = endings.items;
    return f;
}

/// the record of a self-describing tour: it says what it is as it runs
pub fn selfDescribing(file: []const u8) V.Record {
    return .{ .file = file, .dialect = "protocol", .asserts = 1, .stops = &.{}, .routes = &.{} };
}

pub fn fromValue(a: Allocator, v: J.Value) !Manifest {
    var m = Manifest{};
    if (v.get("run")) |rv| {
        if (rv.get("by")) |x| m.settings.by = x.str_();
        if (rv.get("root")) |x| m.settings.root = x.str_();
        if (rv.get("topic")) |x| m.settings.topic = x.str_();
        if (rv.get("subject")) |x| m.settings.subject = x.str_();
        if (rv.get("refusal")) |x| m.settings.refusal = x.str_();
        if (rv.get("seed")) |x| m.settings.seed = x.num_();
        if (rv.get("repeat")) |x| m.settings.repeat = x.num_();
        if (rv.get("timeout_ms")) |x| m.settings.timeout_ms = x.num_();
        if (rv.get("start_ms")) |x| m.settings.start_ms = x.num_();
        if (rv.get("evidence")) |x| m.settings.evidence = Ev.fromValue(x);
        if (rv.get("ladder")) |x| m.settings.ladder = x.truthy();
        if (rv.get("impact")) |x| m.settings.impact = try Ev.impactFromValue(a, x);
    }
    m.settings.skipped = try strings(a, v.get("skipped"));
    m.settings.topics_skipped = try strings(a, v.get("topics_skipped"));
    var tours: std.ArrayList(TourSpec) = .empty;
    if (v.get("tours")) |tv| {
        for (tv.items()) |t| {
            const file = if (t.get("file")) |x| x.str_() else "";
            var env: std.ArrayList(W.Env) = .empty;
            if (t.get("env")) |ev| switch (ev) {
                .obj => |pairs| for (pairs) |p| try env.append(a, .{ .key = p.key, .value = p.val.str_() }),
                else => {},
            };
            try tours.append(a, .{
                .file = file,
                .cwd = if (t.get("cwd")) |x| (if (x.str_().len > 0) x.str_() else null) else null,
                .argv = try strings(a, t.get("argv")),
                .env = env.items,
                .readable = if (t.get("readable")) |x| x.truthy() else true,
                .record = if (t.get("record")) |rv| try V.recordFromValue(a, rv) else selfDescribing(file),
                .face = try faceFrom(a, t.get("face")),
            });
        }
    }
    m.tours = tours.items;
    return m;
}

// ── tests ────────────────────────────────────────────────────

const testing = std.testing;
const builtin = @import("builtin");

test "a signature is the state and the ending, then three letters of each claim" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const lines = [_]V.Line{
        .{ .text = "[testoor stop s]", .at = 0.25 },
        .{ .text = "[testoor ok one]", .at = 0.5 },
        .{ .text = "[testoor fail two]", .at = 0.75 },
    };
    const t = try V.verdict(a, selfDescribing("t.py"), &lines, .{ .exit = 0, .hung = false, .stderr = "", .wall_ms = 1000, .seed = 5, .unreadable = false, .face = .{} });
    try testing.expectEqualStrings("diverged/finished,kep,div", try signature(a, t));
}
test "a claim whose text ends in a space is one claim, kept once (found by a probe on Haro's courts, 2026-12-02)" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    // a court's refusal, cut to a width, can end on a space: the claim was counted kept AND unjudged
    const lines = [_]V.Line{
        .{ .text = "[testoor plan 2]", .at = 0.1 },
        .{ .text = "[testoor stop  s ]", .at = 0.2 },
        .{ .text = "[testoor ok ends in a space ]", .at = 0.3 },
        .{ .text = "[testoor fail  starts with one]", .at = 0.4 },
    };
    const t = try V.verdict(a, selfDescribing("t.py"), &lines, .{ .exit = 0, .hung = false, .stderr = "", .wall_ms = 1000, .seed = 5, .unreadable = false, .face = .{} });
    try testing.expectEqualStrings("diverged/finished,kep,div", try signature(a, t));
    try testing.expectEqual(@as(i64, 1), t.run.kept);
    try testing.expectEqual(@as(i64, 1), t.run.diverged);
    try testing.expectEqual(@as(i64, 0), t.run.unjudged);
    try testing.expectEqual(@as(usize, 1), t.run.stops.len);
    try testing.expectEqualStrings("s", t.run.stops[0].title);
    try testing.expectEqual(@as(usize, 2), t.run.stops[0].claims.items.len);
}
test "A TOUR WITH NO CLAIM JUDGED NOTHING: it is unjudged whether it broke or finished, and a break still fails the run" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const err = [_]V.Line{.{ .text = "Error (E9) : Can't open file nothere.haro", .at = 0.1 }};
    const broke = try V.verdict(a, selfDescribing("b.haro"), &err, .{ .exit = 1, .hung = false, .stderr = "", .wall_ms = 200, .seed = 5, .unreadable = false, .face = .{} });
    try testing.expectEqualStrings("broke", broke.run.end);
    try testing.expectEqual(V.State.unjudged, broke.run.state);
    try testing.expectEqual(@as(i64, 1), L.exitCode(.{}, &.{broke}));
    const quiet = try V.verdict(a, selfDescribing("q.haro"), &.{}, .{ .exit = 0, .hung = false, .stderr = "", .wall_ms = 200, .seed = 5, .unreadable = false, .face = .{} });
    try testing.expectEqualStrings("finished", quiet.run.end);
    try testing.expectEqual(V.State.unjudged, quiet.run.state);
    try testing.expectEqual(@as(i64, 0), L.exitCode(.{}, &.{quiet}));
}

test "{seed} in an argv element is replaced by the seed, as Ring prints it" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const out = try seedArgv(a, &.{ "prog", "--testoor-seed", "{seed}", "x{seed}y" }, 42);
    try testing.expectEqualStrings("42", out[2]);
    try testing.expectEqualStrings("x42y", out[3]);
    try testing.expectEqualStrings("prog", out[0]);
}

test "a manifest is read: settings, skipped, a tour with a record and one that describes itself" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const doc =
        \\{"run":{"by":"stz","root":"t","seed":7,"repeat":2,"timeout_ms":5000},
        \\ "skipped":["x.ring"],
        \\ "tours":[{"file":"a.py","cwd":"t","argv":["python","a.py"],"env":{"K":"V"}},
        \\          {"file":"b.ring","readable":0,"record":{"file":"b.ring","dialect":"narrated","asserts":1,"stops":[],"routes":[]}}]}
    ;
    const m = try fromValue(a, try J.parse(a, doc));
    try testing.expectEqualStrings("stz", m.settings.by);
    try testing.expectEqual(@as(f64, 7), m.settings.seed);
    try testing.expectEqual(@as(f64, 2), m.settings.repeat);
    try testing.expectEqual(@as(usize, 1), m.settings.skipped.len);
    try testing.expectEqual(@as(usize, 2), m.tours.len);
    try testing.expectEqualStrings("protocol", m.tours[0].record.dialect);
    try testing.expectEqualStrings("V", m.tours[0].env[0].value);
    try testing.expect(!m.tours[1].readable);
    // a manifest that names no start deadline has none, and its logbook does not mention one
    try testing.expectEqual(@as(f64, 0), m.settings.start_ms);
    var b = T.Buf.init(a);
    try L.runJson(&b, m.settings, &.{});
    try testing.expect(T.find(try b.done(), "start_ms") == 0);
}

test "TWO DEADLINES: a manifest's start deadline is read, and the logbook says it was applied" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const doc =
        \\{"run":{"by":"stz","root":"t","seed":7,"timeout_ms":5000,"start_ms":1200000},"tours":[]}
    ;
    const m = try fromValue(a, try J.parse(a, doc));
    try testing.expectEqual(@as(f64, 1200000), m.settings.start_ms);
    var b = T.Buf.init(a);
    try L.runJson(&b, m.settings, &.{});
    try testing.expect(T.find(try b.done(), "\"timeout_ms\":5000,\"start_ms\":1200000,") > 0);
}

test "a tour that cannot be read is named and not run; a refused run walks nothing" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const ts = TourSpec{ .file = "b.ring", .readable = false, .record = .{ .file = "b.ring", .dialect = "narrated", .asserts = 1, .stops = &.{}, .routes = &.{} } };
    const r = try run(a, .{ .settings = .{ .seed = 3 }, .tours = &.{ts} }, null);
    try testing.expectEqual(@as(usize, 1), r.tours.len);
    try testing.expectEqualStrings("unreadable", r.tours[0].run.end);
    try testing.expectEqual(@as(i64, 1), L.exitCode(r.settings, r.tours));
    const refused = try run(a, .{ .settings = .{ .refusal = "no such root: x" }, .tours = &.{ts} }, null);
    try testing.expectEqual(@as(usize, 0), refused.tours.len);
    try testing.expectEqual(@as(i64, 2), L.exitCode(refused.settings, refused.tours));
}

test "a self-describing tour is walked and judged end to end, with the exit the runner owns" {
    if (builtin.os.tag != .windows) return error.SkipZigTest;
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const argv_ok = [_][]const u8{ "cmd.exe", "/c", "echo [testoor stop first]&& echo [testoor ok it holds]&& echo [testoor end timed]" };
    const argv_bad = [_][]const u8{ "cmd.exe", "/c", "echo [testoor stop second]&& echo [testoor fail it does not]" };
    const specs = [_]TourSpec{
        .{ .file = "ok.py", .argv = &argv_ok, .record = selfDescribing("ok.py") },
        .{ .file = "bad.py", .argv = &argv_bad, .record = selfDescribing("bad.py") },
    };
    const r = try run(a, .{ .settings = .{ .seed = 9, .timeout_ms = 20000 }, .tours = &specs }, null);
    try testing.expectEqual(@as(usize, 2), r.tours.len);
    try testing.expectEqualStrings("kept", r.tours[0].run.state.name());
    try testing.expectEqualStrings("diverged", r.tours[1].run.state.name());
    try testing.expectEqual(@as(i64, 1), L.exitCode(r.settings, r.tours));
    var b = T.Buf.init(a);
    try L.runJson(&b, r.settings, r.tours);
    const j = try b.done();
    try testing.expect(std.mem.indexOf(u8, j, "\"owned\":2,\"run\":2") != null);
    try testing.expect(std.mem.indexOf(u8, j, "\"seed\":9") != null);
}

test "THE SIDE FILE: a node line a tour writes there is the tour's, judged against the run's graph, and nothing else of it is read" {
    if (builtin.os.tag != .windows) return error.SkipZigTest;
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    // the tour writes Gross twice to the side file and prints only its claims; a claim line there is not the tour's. The
    // child is PowerShell: the side file's path may hold a space, and cmd.exe does not read the escaped quotes a path needs
    const cmd = "'[testoor stop s]'; '[testoor ok it holds]'; Add-Content -LiteralPath $env:TESTOOR_NODES -Value '[testoor node Gross]'; Add-Content -LiteralPath $env:TESTOOR_NODES -Value '[testoor node gross]'; Add-Content -LiteralPath $env:TESTOOR_NODES -Value '[testoor fail never]'";
    const argv = [_][]const u8{ "powershell.exe", "-NoProfile", "-NonInteractive", "-Command", cmd };
    const names = [_][]const u8{"Vat"};
    const specs = [_]TourSpec{.{ .file = "inv.py", .argv = &argv, .record = selfDescribing("inv.py"), .names = &names }};
    const gd = try J.parse(a, "{\"testoor\":\"graph\",\"protocol\":2,\"subject\":\"inv\",\"language\":\"haro\",\"fold\":\"ascii\",\"complete\":true,\"why\":\"\",\"nodes\":[{\"id\":\"Gross\",\"name\":\"Gross\",\"kind\":\"function\",\"file\":\"inv.haro\",\"line\":1},{\"id\":\"Vat\",\"name\":\"Vat\",\"kind\":\"function\",\"file\":\"inv.haro\",\"line\":5},{\"id\":\"Label\",\"name\":\"Label\",\"kind\":\"function\",\"file\":\"inv.haro\",\"line\":9}],\"edges\":[]}");
    const g = try G.fromValue(a, gd);
    const r = try run(a, .{ .settings = .{ .seed = 1, .timeout_ms = 20000 }, .tours = &specs, .graph = g }, null);
    try testing.expectEqualStrings("kept", r.tours[0].run.state.name());
    try testing.expectEqual(@as(usize, 2), r.tours[0].nodes.len);
    try testing.expectEqualStrings("Gross", r.tours[0].nodes[0].id);
    try testing.expectEqualStrings("observed", r.tours[0].nodes[0].evidence);
    try testing.expectEqual(@as(i64, 2), r.tours[0].nodes[0].hits);
    try testing.expectEqualStrings("Vat", r.tours[0].nodes[1].id);
    try testing.expectEqualStrings("named", r.tours[0].nodes[1].evidence);
}

test "a tour whose walks disagree is flaky, and one whose walks agree is not" {
    if (builtin.os.tag != .windows) return error.SkipZigTest;
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    // the marker file is the ambient fact: the first walk fails and leaves it, the second passes
    const marker = "testoor_flaky_marker.tmp";
    std.fs.cwd().deleteFile(marker) catch {};
    defer std.fs.cwd().deleteFile(marker) catch {};
    const cmd = "if exist testoor_flaky_marker.tmp (echo [testoor stop s]&& echo [testoor ok lucky]) else (echo x>testoor_flaky_marker.tmp&& echo [testoor stop s]&& echo [testoor fail unlucky])";
    const argv_flaky = [_][]const u8{ "cmd.exe", "/c", cmd };
    const argv_stable = [_][]const u8{ "cmd.exe", "/c", "echo [testoor stop s]&& echo [testoor ok same]" };
    const specs = [_]TourSpec{
        .{ .file = "flaky.py", .argv = &argv_flaky, .record = selfDescribing("flaky.py") },
        .{ .file = "stable.py", .argv = &argv_stable, .record = selfDescribing("stable.py") },
    };
    const r = try run(a, .{ .settings = .{ .seed = 1, .repeat = 2, .timeout_ms = 20000 }, .tours = &specs }, null);
    try testing.expect(r.tours[0].flaky);
    try testing.expect(!r.tours[1].flaky);
    try testing.expectEqual(@as(i64, 1), L.exitCode(r.settings, r.tours));
}
