//! Rungs 1 and 2 of TESTOOR_ON_HARO.md (ruled by the Principal, 2026-12-02: "Yes, re-ground Testoor on Haro, start
//! rungs 1 and 2"): the tests of a language declared in Haro, read as tours.
//!
//! A declared language is tested by sentences, each with the verdict its court must give. Haro keeps them as case
//! files (`spike/vNN/court_cases.json`): each case runs one verb of the court on a sentence -- or a `sequence` of steps on
//! one copy of it -- and states what the court must answer. Testoor reads a case file unchanged: each case is a stop,
//! each thing it states is a claim, and a refusal is expected BY ITS NAME, the code of the court's diagnostic, never by
//! the words of its message (rung 2).
//!
//! What a case may state, as Haro's own guard judges it (`spike/haro_forge.py`, ledger_stage):
//!   first     a fragment of the first line of the output
//!   refused   the first line is not "ok"
//!   counts    each kind's count, read from the "count KIND N" lines of an accepted sentence
//!   contains  fragments of the whole output;  lacks  fragments that must be absent
//!   diagnose  the first diagnostic of the court's machine form: its code, its cites in order, its severity if stated
//!   record    the C2 record on the second line of a refused refinement: its code, the cites it must carry, its shape
//!   revert    the inverse of an admitted refinement restores the sentence byte for byte
//! and, when a second runtime is given (Haro's checked build), every case states one more claim: the two runtimes
//! print the same bytes.
//!
//! The language is read, never guessed: from `--language`; else from the declaration the file's `meta` case names
//! (its `DEFINE LANGUAGE name`); else from the most common extension of its sentences that has a court beside it.
//! A case's own `court` wins. Testoor writes nothing in the language's folder: a refinement is made on a copy.

const std = @import("std");
const Allocator = std.mem.Allocator;
const testing = std.testing;
const T = @import("testoor_text.zig");
const J = @import("testoor_json.zig");
const W = @import("testoor_walk.zig");

pub const Count = struct { kind: []const u8, n: i64 };
pub const Diag = struct { code: []const u8, cites: []const []const u8, severity: ?[]const u8 = null };
pub const Step = struct { verb: []const u8, args: []const []const u8 };

pub const Case = struct {
    id: []const u8,
    name: []const u8,
    verb: []const u8,
    court: ?[]const u8 = null,
    steps: []const Step,
    first: ?[]const u8 = null,
    refused: bool = false,
    contains: []const []const u8 = &.{},
    lacks: []const []const u8 = &.{},
    counts: []const Count = &.{},
    diagnose: ?Diag = null,
    record: ?Diag = null,
    revert: bool = false,
};

/// A claim, and for one that names a value, what was expected and what the court gave: printed under the claim when it
/// fails, as the `expected:` and `got:` lines the judge keeps (protocol 3 section 6.20)
pub const Claim = struct { text: []const u8, ok: bool, want: []const u8 = "", got: []const u8 = "" };

fn strs(a: Allocator, v: ?J.Value) ![]const []const u8 {
    var out: std.ArrayList([]const u8) = .empty;
    if (v) |x| for (x.items()) |s| try out.append(a, s.str_());
    return out.items;
}

fn diagOf(a: Allocator, v: ?J.Value) !?Diag {
    const d = v orelse return null;
    const sev = d.get("severity");
    return .{ .code = (d.get("code") orelse return null).str_(), .cites = try strs(a, d.get("cites")), .severity = if (sev) |s| s.str_() else null };
}

/// a case file, read: the cases in their order
pub fn read(a: Allocator, text: []const u8) ![]Case {
    const doc = J.parse(a, text) catch return error.NotACaseFile;
    const cv = doc.get("cases") orelse return error.NotACaseFile;
    var out: std.ArrayList(Case) = .empty;
    for (cv.items()) |c| {
        const verb = (c.get("verb") orelse return error.NotACaseFile).str_();
        var steps: std.ArrayList(Step) = .empty;
        if (std.mem.eql(u8, verb, "sequence")) {
            for ((c.get("steps") orelse return error.NotACaseFile).items()) |s| {
                const parts = try strs(a, s);
                if (parts.len == 0) return error.NotACaseFile;
                try steps.append(a, .{ .verb = parts[0], .args = parts[1..] });
            }
        } else {
            try steps.append(a, .{ .verb = verb, .args = try strs(a, c.get("args")) });
        }
        var counts: std.ArrayList(Count) = .empty;
        if (c.get("counts")) |cs| switch (cs) {
            .obj => |pairs| for (pairs) |pr| try counts.append(a, .{ .kind = pr.key, .n = pr.val.int_() }),
            else => {},
        };
        try out.append(a, .{
            .id = (c.get("id") orelse return error.NotACaseFile).str_(),
            .name = if (c.get("name")) |n| n.str_() else "",
            .verb = verb,
            .court = if (c.get("court")) |x| x.str_() else null,
            .steps = steps.items,
            .first = if (c.get("first")) |x| x.str_() else null,
            .refused = if (c.get("refused")) |x| x.truthy() else false,
            .contains = try strs(a, c.get("contains")),
            .lacks = try strs(a, c.get("lacks")),
            .counts = counts.items,
            .diagnose = try diagOf(a, c.get("diagnose")),
            .record = try diagOf(a, c.get("record")),
            .revert = if (c.get("revert")) |x| x.truthy() else false,
        });
    }
    return out.items;
}

/// how many claims a case states, before it runs (the tour's plan)
pub fn claimCount(c: Case, twin: bool) usize {
    var n: usize = 0;
    if (c.first != null) n += 1;
    if (c.refused) n += 1;
    n += c.counts.len + c.contains.len + c.lacks.len;
    if (c.diagnose != null) n += 1;
    if (c.record != null) n += 1;
    if (c.revert) n += 1;
    if (twin and n > 0) n += 1;
    return n;
}

// ── judging one output ──────────────────────────────────────

fn quoted(a: Allocator, frag: []const u8) ![]const u8 {
    const one = try T.replaceAll(a, frag, "\n", " ");
    const cut = if (one.len > 72) try std.mem.concat(a, u8, &.{ one[0..69], "..." }) else one;
    return std.fmt.allocPrint(a, "'{s}'", .{cut});
}

fn joinList(a: Allocator, xs: []const []const u8) ![]const u8 {
    return std.mem.join(a, ", ", xs);
}

fn isCode(s: []const u8) bool {
    // ^[A-Z][A-Z0-9]*([_-][A-Z0-9]+)*$
    if (s.len == 0 or !std.ascii.isUpper(s[0])) return false;
    var prev_sep = false;
    for (s[1..]) |ch| {
        if (ch == '_' or ch == '-') {
            if (prev_sep) return false;
            prev_sep = true;
        } else if (std.ascii.isUpper(ch) or std.ascii.isDigit(ch)) {
            prev_sep = false;
        } else return false;
    }
    return !prev_sep;
}

fn isCite(s: []const u8) bool {
    // ^(rule|article|right|pattern):[A-Za-z0-9_.-]+$
    const colon = std.mem.indexOfScalar(u8, s, ':') orelse return false;
    const head = s[0..colon];
    if (!(std.mem.eql(u8, head, "rule") or std.mem.eql(u8, head, "article") or std.mem.eql(u8, head, "right") or std.mem.eql(u8, head, "pattern"))) return false;
    const tail = s[colon + 1 ..];
    if (tail.len == 0) return false;
    for (tail) |ch| if (!(std.ascii.isAlphanumeric(ch) or ch == '_' or ch == '.' or ch == '-')) return false;
    return true;
}

/// the shape of a refusal's record, which Haro's contract names C2, as Haro's guard checks it (c2_valid): its six parts
/// (`code`, `severity`, `message`, `span`, `cites`, `language`), each in its format. Null when it holds, else what is wrong
fn c2Defect(rec: J.Value) ?[]const u8 {
    for ([_][]const u8{ "code", "severity", "message", "span", "cites", "language" }) |k| {
        if (rec.get(k) == null) return "a key is missing";
    }
    if (!isCode(rec.get("code").?.str_())) return "the code is not in the format";
    const sev = rec.get("severity").?.str_();
    if (!std.mem.eql(u8, sev, "error") and !std.mem.eql(u8, sev, "warning")) return "the severity is off the ladder";
    const span = rec.get("span").?;
    if (span.get("file") == null) return "the span has no file";
    const line = span.get("line") orelse return "the span has no line";
    switch (line) {
        .num => |n| if (n != @floor(n)) return "the span's line is not whole",
        else => return "the span's line is not a number",
    }
    for (rec.get("cites").?.items()) |c| if (!isCite(c.str_())) return "a cite is not in the format";
    const lang = rec.get("language").?.str_();
    if (lang.len == 0 or !std.ascii.isLower(lang[0])) return "the language is not a name";
    for (lang) |ch| if (!(std.ascii.isLower(ch) or std.ascii.isDigit(ch) or ch == '_')) return "the language is not a name";
    switch (rec) {
        .obj => |pairs| for (pairs) |p| {
            switch (p.val) {
                .null, .bool => return "an extension is a bare boolean or null",
                else => {},
            }
        },
        else => {},
    }
    return null;
}

fn citesEqual(got: []const J.Value, want: []const []const u8) bool {
    if (got.len != want.len) return false;
    for (got, want) |g, w| if (!std.mem.eql(u8, g.str_(), w)) return false;
    return true;
}

fn hasCite(got: []const J.Value, want: []const u8) bool {
    for (got) |g| if (std.mem.eql(u8, g.str_(), want)) return true;
    return false;
}

/// What the case states, judged on the court's output (the outputs of its steps, joined by a line). One claim for each
/// thing the case states, in the order of the case.
pub fn judge(a: Allocator, c: Case, out_raw: []const u8) ![]Claim {
    const out = try T.replaceAll(a, out_raw, "\r\n", "\n");
    var lines: std.ArrayList([]const u8) = .empty;
    var it = std.mem.splitScalar(u8, out, '\n');
    while (it.next()) |l| if (l.len > 0) try lines.append(a, l);
    const first: []const u8 = if (lines.items.len > 0) lines.items[0] else "";
    const accepted = std.mem.eql(u8, first, "ok");
    var claims: std.ArrayList(Claim) = .empty;

    if (c.first) |f| try claims.append(a, .{ .text = try std.fmt.allocPrint(a, "the first line holds {s}", .{try quoted(a, f)}), .ok = std.mem.indexOf(u8, first, f) != null, .want = f, .got = first });
    // refused: the court's first line is no acceptance, neither `ok` nor, for a refinement, `admitted:`. Haro's guard asks
    // only that it not begin with `ok` (haro_forge.py), which an accepted refinement satisfies too: a claim that could not
    // fail on the one thing it is about. Testoor asks both (2026-12-10).
    if (c.refused) try claims.append(a, .{ .text = "the sentence is refused", .ok = !T.startsWith(first, "ok") and !T.startsWith(first, "admitted:") });
    for (c.counts) |k| {
        var got: ?i64 = null;
        if (accepted) for (lines.items[1..]) |l| {
            const head = try std.fmt.allocPrint(a, "count {s} ", .{k.kind});
            if (T.startsWith(l, head)) got = std.fmt.parseInt(i64, std.mem.trim(u8, l[head.len..], " "), 10) catch null;
        };
        try claims.append(a, .{ .text = try std.fmt.allocPrint(a, "the sentence holds {d} {s}", .{ k.n, k.kind }), .ok = got != null and got.? == k.n, .want = try std.fmt.allocPrint(a, "{d} {s}", .{ k.n, k.kind }), .got = if (got) |g| try std.fmt.allocPrint(a, "{d} {s}", .{ g, k.kind }) else if (accepted) try std.fmt.allocPrint(a, "no count of {s}", .{k.kind}) else "a refusal" });
    }
    for (c.contains) |f| try claims.append(a, .{ .text = try std.fmt.allocPrint(a, "the court says {s}", .{try quoted(a, f)}), .ok = std.mem.indexOf(u8, out, f) != null });
    for (c.lacks) |f| try claims.append(a, .{ .text = try std.fmt.allocPrint(a, "the court does not say {s}", .{try quoted(a, f)}), .ok = std.mem.indexOf(u8, out, f) == null });
    if (c.diagnose) |want| {
        // rung 2: the refusal is expected by its name, read from the court's machine form
        var ok = false;
        var gave: []const u8 = "no diagnostic";
        if (J.parse(a, out)) |doc| {
            if (doc.get("diagnostics")) |ds| {
                const items = ds.items();
                if (items.len > 0) {
                    const d = items[0];
                    const code = if (d.get("code")) |x| x.str_() else "";
                    const cites: []const J.Value = if (d.get("cites")) |x| x.items() else &.{};
                    ok = std.mem.eql(u8, code, want.code) and citesEqual(cites, want.cites);
                    if (want.severity) |sv| ok = ok and std.mem.eql(u8, if (d.get("severity")) |x| x.str_() else "", sv);
                    var gc: std.ArrayList([]const u8) = .empty;
                    for (cites) |x| try gc.append(a, x.str_());
                    gave = if (gc.items.len > 0) try std.fmt.allocPrint(a, "{s}, citing {s}", .{ code, try joinList(a, gc.items) }) else code;
                }
            }
        } else |_| {}
        const cites = if (want.cites.len > 0) try std.fmt.allocPrint(a, ", citing {s}", .{try joinList(a, want.cites)}) else "";
        try claims.append(a, .{ .text = try std.fmt.allocPrint(a, "refused as {s}{s}", .{ want.code, cites }), .ok = ok, .want = try std.fmt.allocPrint(a, "{s}{s}", .{ want.code, cites }), .got = gave });
    }
    if (c.record) |want| {
        var ok = false;
        if (lines.items.len > 1) {
            if (J.parse(a, lines.items[1])) |rec| {
                const code = if (rec.get("code")) |x| x.str_() else "";
                const cites: []const J.Value = if (rec.get("cites")) |x| x.items() else &.{};
                ok = std.mem.eql(u8, code, want.code);
                for (want.cites) |w| ok = ok and hasCite(cites, w);
                ok = ok and c2Defect(rec) == null;
            } else |_| {}
        }
        const cites = if (want.cites.len > 0) try std.fmt.allocPrint(a, ", citing {s}", .{try joinList(a, want.cites)}) else "";
        try claims.append(a, .{ .text = try std.fmt.allocPrint(a, "the refinement is refused as {s}{s}, in a record with its six parts", .{ want.code, cites }), .ok = ok });
    }
    if (c.revert) try claims.append(a, .{ .text = "the inverse restores the sentence byte for byte", .ok = std.mem.indexOf(u8, out, "[revert] restored byte for byte") != null });
    return claims.items;
}

// ── the language ─────────────────────────────────────────────

fn join2(a: Allocator, dir: []const u8, name: []const u8) ![]const u8 {
    return std.fs.path.join(a, &.{ dir, name });
}

fn exists(path: []const u8) bool {
    std.fs.cwd().access(path, .{}) catch return false;
    return true;
}

/// the name a declaration gives its language, `DEFINE LANGUAGE name`, or null
pub fn languageDeclared(text: []const u8) ?[]const u8 {
    const key = "DEFINE LANGUAGE ";
    var at: usize = 0;
    while (std.mem.indexOfPos(u8, text, at, key)) |i| {
        var j = i + key.len;
        while (j < text.len and text[j] == ' ') j += 1;
        const s = j;
        while (j < text.len and (std.ascii.isAlphanumeric(text[j]) or text[j] == '_')) j += 1;
        if (j > s) return text[s..j];
        at = i + key.len;
    }
    return null;
}

/// The language of a case file (see the header): given, declared by the `meta` case's declaration, or the most common
/// extension of its sentences whose court is beside it. Null when none is found.
pub fn languageOf(a: Allocator, cases: []const Case, courts: []const u8) !?[]const u8 {
    for (cases) |c| for (c.steps) |s| {
        if (std.mem.eql(u8, s.verb, "meta") and s.args.len > 0) {
            const text = std.fs.cwd().readFileAlloc(a, try join2(a, courts, s.args[0]), 16 * 1024 * 1024) catch continue;
            if (languageDeclared(text)) |n| return n;
        }
    };
    var names: std.ArrayList([]const u8) = .empty;
    var counts: std.ArrayList(usize) = .empty;
    for (cases) |c| for (c.steps) |s| for (s.args) |arg| {
        const dot = std.mem.lastIndexOfScalar(u8, arg, '.') orelse continue;
        const ext = arg[dot + 1 ..];
        if (ext.len == 0 or std.mem.eql(u8, ext, "haro") or std.mem.eql(u8, ext, "rfn") or std.mem.eql(u8, ext, "json")) continue;
        var found = false;
        for (names.items, 0..) |n, k| if (std.mem.eql(u8, n, ext)) {
            counts.items[k] += 1;
            found = true;
        };
        if (!found) {
            try names.append(a, ext);
            try counts.append(a, 1);
        }
    };
    var best: ?[]const u8 = null;
    var best_n: usize = 0;
    for (names.items, counts.items) |n, k| {
        if (k <= best_n) continue;
        if (!exists(try join2(a, courts, try std.fmt.allocPrint(a, "{s}_court.haro", .{n})))) continue;
        best = n;
        best_n = k;
    }
    return best;
}

// ── running a case ──────────────────────────────────────────

pub const Ctx = struct {
    haro: []const u8,
    /// a second runtime, Haro's checked build: every case then states that both print the same bytes
    twin: ?[]const u8 = null,
    /// the folder holding the language's court, its declaration and its sentences; the courts run from it
    courts: []const u8,
    language: []const u8,
    timeout_ms: f64 = 120_000,
};

const nocache = [_]W.Env{.{ .key = "HARO_NOCACHE", .value = "1" }};

fn runOne(a: Allocator, ctx: Ctx, exe: []const u8, argv_tail: []const []const u8) ![]const u8 {
    const argv = try a.alloc([]const u8, argv_tail.len + 1);
    argv[0] = exe;
    @memcpy(argv[1..], argv_tail);
    // as Haro's own guard runs a court: from the language's folder, with no image kept between runs; stdout only
    const w = try W.walk(a, .{ .argv = argv, .cwd = ctx.courts, .env = &nocache, .timeout_ms = ctx.timeout_ms });
    var b = T.Buf.init(a);
    for (w.lines, 0..) |l, i| {
        if (i > 0) try b.c('\n');
        try b.s(l.text);
    }
    if (w.hung) try b.s("\n[testoor-cases] the court did not answer before its deadline");
    return b.done();
}

fn tempDir(a: Allocator, label: []const u8) ![]const u8 {
    const base = std.process.getEnvVarOwned(a, "TEMP") catch std.process.getEnvVarOwned(a, "TMPDIR") catch try a.dupe(u8, "/tmp");
    const dir = try std.fmt.allocPrint(a, "{s}{c}testoor-cases-{x}-{s}", .{ base, std.fs.path.sep, std.crypto.random.int(u64), label });
    try std.fs.cwd().makePath(dir);
    return dir;
}

/// The output of one case on one runtime: its steps in order, joined by a line, as Haro's guard joins them.
pub fn runCase(a: Allocator, ctx: Ctx, c: Case, exe: []const u8, label: []const u8) ![]const u8 {
    const court = c.court orelse try std.fmt.allocPrint(a, "{s}_court.haro", .{ctx.language});
    var parts: std.ArrayList([]const u8) = .empty;
    var copy_dir: ?[]const u8 = null;
    defer if (copy_dir) |d| std.fs.cwd().deleteTree(d) catch {};
    // a refinement writes beside its sentence: one copy per case and runtime, shared by the steps of a sequence
    var copies: std.ArrayList([2][]const u8) = .empty;
    for (c.steps) |s| {
        var tail: std.ArrayList([]const u8) = .empty;
        if (std.mem.eql(u8, s.verb, "meta")) {
            try tail.append(a, "haro.haro");
            try tail.appendSlice(a, s.args);
            try parts.append(a, try runOne(a, ctx, exe, tail.items));
        } else if ((std.mem.eql(u8, s.verb, "refine") or std.mem.eql(u8, s.verb, "audit")) and s.args.len > 0) {
            if (copy_dir == null) copy_dir = try tempDir(a, label);
            const src_rel = s.args[0];
            var sent: ?[]const u8 = null;
            for (copies.items) |cp| if (std.mem.eql(u8, cp[0], src_rel)) {
                sent = cp[1];
            };
            if (sent == null) {
                const dst = try join2(a, copy_dir.?, std.fs.path.basename(src_rel));
                try std.fs.cwd().copyFile(try join2(a, ctx.courts, src_rel), std.fs.cwd(), dst, .{});
                try copies.append(a, .{ src_rel, dst });
                sent = dst;
            }
            try tail.appendSlice(a, &.{ court, s.verb, sent.? });
            for (s.args[1..]) |x| try tail.append(a, try join2(a, ctx.courts, x));
            var out = try runOne(a, ctx, exe, tail.items);
            // the admitted line and the chain's path name this copy: one name for every runtime
            out = try T.replaceAll(a, out, copy_dir.?, "<copy>");
            if (std.mem.eql(u8, s.verb, "refine") and c.revert) {
                const src = try std.fs.cwd().readFileAlloc(a, try join2(a, ctx.courts, src_rel), 64 * 1024 * 1024);
                const refined = try std.mem.concat(a, u8, &.{ sent.?, ".refined" });
                const rv = try runOne(a, ctx, exe, &.{ court, "refine", refined, try std.mem.concat(a, u8, &.{ sent.?, ".revert.rfn" }) });
                const back = std.fs.cwd().readFileAlloc(a, try std.mem.concat(a, u8, &.{ refined, ".refined" }), 64 * 1024 * 1024) catch "";
                const restored = T.startsWith(rv, "admitted:") and std.mem.eql(u8, back, src);
                const first_line = if (std.mem.indexOfScalar(u8, rv, '\n')) |k| rv[0..k] else rv;
                out = try std.mem.concat(a, u8, &.{ out, if (restored) "\n[revert] restored byte for byte" else try std.fmt.allocPrint(a, "\n[revert] NOT restored: {s}", .{first_line}) });
            }
            try parts.append(a, out);
        } else {
            try tail.appendSlice(a, &.{ court, s.verb });
            try tail.appendSlice(a, s.args);
            try parts.append(a, try runOne(a, ctx, exe, tail.items));
        }
    }
    return std.mem.join(a, "\n", parts.items);
}

// ── the tour: a case file printed as Testoor's protocol lines ─

fn clean(a: Allocator, s: []const u8) ![]const u8 {
    const one = try T.replaceAll(a, try T.replaceAll(a, s, "\r", " "), "\n", " ");
    return T.trimSp(one);
}

/// Every case of the file run and judged, written as a self-describing tour (TESTOOR_PROTOCOL.md section 3): one stop
/// a case, one claim a thing it states. A case that states nothing is a stop with no claim, which the judge counts as
/// not judged and names.
pub fn tour(a: Allocator, ctx: Ctx, cases: []const Case, w: *std.Io.Writer) !void {
    var plan: usize = 0;
    for (cases) |c| plan += claimCount(c, ctx.twin != null);
    try w.print("[testoor plan {d}]\n", .{plan + 1});
    // the first stop names the language and claims its court is there: a case file whose court is missing says so once
    const court = try std.fmt.allocPrint(a, "{s}_court.haro", .{ctx.language});
    try w.print("[testoor stop (the language) {s}]\n", .{ctx.language});
    try w.print("[testoor {s} its court {s} is in {s}]\n", .{ if (exists(try join2(a, ctx.courts, court))) "ok" else "fail", court, try clean(a, ctx.courts) });
    for (cases) |c| {
        try w.print("[testoor stop {s} {s}]\n", .{ try clean(a, c.id), try clean(a, c.name) });
        try w.flush();
        if (claimCount(c, false) == 0) continue;
        const out = try runCase(a, ctx, c, ctx.haro, "haro");
        for (try judge(a, c, out)) |cl| {
            try w.print("[testoor {s} {s}]\n", .{ if (cl.ok) "ok" else "fail", try clean(a, cl.text) });
            // a claim that failed shows what was expected and what the court gave, which the judge keeps on the claim
            if (!cl.ok and cl.want.len > 0) try w.print("    expected: {s}\n    got:      {s}\n", .{ try clean(a, cl.want), try clean(a, cl.got) });
        }
        if (ctx.twin) |twin| {
            const out2 = try runCase(a, ctx, c, twin, "checked");
            try w.print("[testoor {s} the checked build prints the same bytes]\n", .{if (std.mem.eql(u8, out, out2)) "ok" else "fail"});
        }
        try w.flush();
    }
}

// ── tests ────────────────────────────────────────────────────

const sample =
    \\{"name": "a bank", "cases": [
    \\ {"id": "W1", "name": "clean", "verb": "check", "args": ["bank/t.bank"], "first": "ok", "counts": {"ACCOUNT": 2, "VAULT": 1}},
    \\ {"id": "W3", "name": "no holder", "verb": "check", "args": ["bank/n.bank"], "refused": true, "contains": ["HELD_BY is required"], "lacks": ["ok"]},
    \\ {"id": "W4", "name": "diagnosed", "verb": "diagnose", "args": ["bank/n.bank"], "diagnose": {"code": "NO_HOLDER", "cites": ["rule:NO_HOLDER", "article:5"]}},
    \\ {"id": "W8", "name": "refined", "verb": "sequence", "steps": [["refine", "bank/t.bank", "bank/up.rfn"], ["check", "bank/t.bank"]], "contains": ["admitted"], "revert": true},
    \\ {"id": "W2", "name": "meta", "verb": "meta", "args": ["bank_v24.haro"]}
    \\]}
;

test "a case file is read: its cases, their steps, what each states" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const cs = try read(a, sample);
    try testing.expectEqual(@as(usize, 5), cs.len);
    try testing.expectEqualStrings("W1", cs[0].id);
    try testing.expectEqual(@as(usize, 2), cs[0].counts.len);
    try testing.expectEqualStrings("VAULT", cs[0].counts[1].kind);
    try testing.expect(cs[1].refused);
    try testing.expectEqualStrings("NO_HOLDER", cs[2].diagnose.?.code);
    try testing.expectEqual(@as(usize, 2), cs[3].steps.len);
    try testing.expectEqualStrings("refine", cs[3].steps[0].verb);
    try testing.expect(cs[3].revert);
    try testing.expectEqual(@as(usize, 3), claimCount(cs[0], false));
    try testing.expectEqual(@as(usize, 4), claimCount(cs[0], true));
    try testing.expectEqual(@as(usize, 0), claimCount(cs[4], true));
    try testing.expectError(error.NotACaseFile, read(a, "{\"cases\": [{\"name\": \"no id\", \"verb\": \"check\"}]}"));
}

test "a sentence accepted: the first line and the counts, judged from the court's lines" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const cs = try read(a, sample);
    const good = try judge(a, cs[0], "ok\r\nname main\r\ncount ACCOUNT 2\r\ncount VAULT 1\r\n");
    try testing.expectEqual(@as(usize, 3), good.len);
    for (good) |c| try testing.expect(c.ok);
    try testing.expectEqualStrings("the sentence holds 2 ACCOUNT", good[1].text);
    // a count read from a refused sentence is no count: the court said no before it counted
    const bad = try judge(a, cs[0], "bank (line 9): HELD_BY is required\ncount ACCOUNT 2\n");
    try testing.expect(!bad[0].ok and !bad[1].ok and !bad[2].ok);
}

test "a refusal expected by its words and by its name (rung 2)" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const cs = try read(a, sample);
    const words = try judge(a, cs[1], "bank (line 9): HELD_BY is required on VAULT orphan_vault [Art. 5]\n");
    try testing.expect(words[0].ok and words[1].ok and words[2].ok);
    try testing.expectEqualStrings("the court does not say 'ok'", words[2].text);
    const accepted = try judge(a, cs[1], "ok\n");
    try testing.expect(!accepted[0].ok);
    const named = try judge(a, cs[2], "{\"diagnostics\": [{\"code\": \"NO_HOLDER\", \"severity\": \"error\", \"cites\": [\"rule:NO_HOLDER\", \"article:5\"]}]}");
    try testing.expectEqual(@as(usize, 1), named.len);
    try testing.expect(named[0].ok);
    try testing.expectEqualStrings("refused as NO_HOLDER, citing rule:NO_HOLDER, article:5", named[0].text);
    // what was expected and what the court gave travel with the claim, for the lines printed under it when it fails
    try testing.expectEqualStrings("NO_HOLDER, citing rule:NO_HOLDER, article:5", named[0].want);
    // another name, or the same cites in another order, is another refusal
    const other = try judge(a, cs[2], "{\"diagnostics\": [{\"code\": \"NO_FLOW\", \"cites\": [\"rule:NO_HOLDER\", \"article:5\"]}]}");
    try testing.expect(!other[0].ok);
    // the refusal the court gave instead, by its name and its cites, for the line `got:` under the failed claim
    try testing.expectEqualStrings("NO_FLOW, citing rule:NO_HOLDER, article:5", other[0].got);
    try testing.expectEqualStrings("no diagnostic", (try judge(a, cs[2], "not a machine form"))[0].got);
    const order = try judge(a, cs[2], "{\"diagnostics\": [{\"code\": \"NO_HOLDER\", \"cites\": [\"article:5\", \"rule:NO_HOLDER\"]}]}");
    try testing.expect(!order[0].ok);
    try testing.expect(!(try judge(a, cs[2], "not a machine form"))[0].ok);
}

test "a refused refinement's record: its name, its cites, and its six parts" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const c = Case{ .id = "R", .name = "", .verb = "refine", .steps = &.{}, .record = .{ .code = "REFINE-POINT", .cites = &.{"rule:refine-point"} } };
    const good = "refused: not a point\n{\"code\": \"REFINE-POINT\", \"severity\": \"error\", \"message\": \"m\", \"span\": {\"file\": \"f\", \"line\": 3}, \"cites\": [\"rule:refine-point\", \"article:1\"], \"language\": \"bank\"}";
    try testing.expect((try judge(a, c, good))[0].ok);
    const bare = "refused\n{\"code\": \"REFINE-POINT\", \"severity\": \"error\", \"message\": \"m\", \"span\": {\"file\": \"f\", \"line\": 3}, \"cites\": [\"rule:refine-point\"], \"language\": \"bank\", \"x\": true}";
    try testing.expect(!(try judge(a, c, bare))[0].ok);
    try testing.expect(!(try judge(a, c, "refused\n{\"code\": \"refine point\"}"))[0].ok);
    try testing.expect(isCode("NO_HOLDER") and isCode("REFINE-POINT") and !isCode("no") and !isCode("A__B") and !isCode("A_"));
    try testing.expect(isCite("article:5") and isCite("rule:a.b-c") and !isCite("law:5") and !isCite("rule:"));
}

test "refused is no acceptance: neither ok nor, for a refinement, admitted" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const c = Case{ .id = "R", .name = "", .verb = "refine", .steps = &.{}, .refused = true };
    try testing.expect((try judge(a, c, "ledger (line 3): trust: posture :llm below the required floor :external\n"))[0].ok);
    try testing.expect(!(try judge(a, c, "admitted: main.CEILING 5000000 -> 9000000 [external] (trust passed); inverse in x.rfn\n"))[0].ok);
    try testing.expect(!(try judge(a, c, "ok\ncount ACCOUNT 2\n"))[0].ok);
}

test "the language is read from the declaration, never guessed" {
    try testing.expectEqualStrings("grants", languageDeclared("-- the grants\nDEFINE LANGUAGE grants AS (\n").?);
    try testing.expectEqualStrings("bank", languageDeclared("DEFINE LANGUAGE  bank\n").?);
    try testing.expect(languageDeclared("DEFINE ACCOUNT main AS ()") == null);
}
