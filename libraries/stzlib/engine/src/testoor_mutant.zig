//! Testoor core -- MUTATION (roadmap P5, TR7; TESTOOR_PROTOCOL_3.md section 6.11): does a tour that RAN a function notice
//! when the function answers wrong? A kept tour that ran a function lifts it to `exemplified` on the ladder, and that grade
//! says the function ran under a kept tour -- never that a claim depends on what it answered. Mutation asks that second
//! question. A chosen `return` is made to answer another value of the same kind, and the tours that ran the function are
//! walked again. A tour whose verdict changes KILLS the mutant. A mutant no tour kills, though the run reached it and its
//! value changed, SURVIVES: the tours run that line and claim nothing its answer decides. A survivor is a finding in the
//! court's rule shape (`rule`, `subject`, `where`, `severity`, `message`).
//!
//! ONE COMPILE FOR EVERY MUTANT. A mutant is a call wrapped around the expression a `return` answers, on its own line:
//!
//!     return TestoorMutant("7", nCount + 1)
//!
//! TestoorMutant, in `_testoor_mutant.haro` at the copy's root, answers the value unchanged unless the variable
//! TESTOOR_MUTANT names its number. Every mutant of a plan stands in the copy at once, so haro.exe compiles the library's
//! image once (`haro prefix`) and a mutant costs only the walks of the tours that ran its function. A copy per mutant cost
//! a compile of the library each: 315 s on 2026-11-27.
//!
//! THE OTHER VALUE, by its kind (`Type()`, measured on haro.exe v0.78): a boolean its negation; a number `1 - x`, of the
//! same kind (an integer or a decimal takes 1, a float takes 1.0f -- haro.exe refuses float + integer -- tried in that
//! order); a text "" ("~" when it was ""); a list [] ([0] when it was []). Any other value -- an object, a pointer -- is
//! answered unchanged and the mutant is INERT. The first call of the mutant in a process appends one line
//! `[testoor mutant K changed KIND]` or `[testoor mutant K inert KIND]` to the file TESTOOR_MUTANT_LOG names; a mutant no line
//! names was not reached by the run, though its function was.
//!
//! WHICH RETURNS. One whose expression is whole on its line: its brackets close there, no text runs past it, no operator
//! or comma ends it, no keyword follows it, no `;` joins a second statement to it, and the next line of code does not begin
//! with an operator, a bracket, a comma, a point or `and`/`or`. The older syntax haro.exe still reads lets an expression run
//! on over lines, so each of these is a return whose wrap could change what it means: it is passed, and named. A line
//! inside a text or a comment block is no return. No line moves.
//!
//! WHICH FUNCTIONS. The graph's functions the walk's tours ran, at most `max_tours` tours each -- weakly walked -- in the
//! order of most callers in the graph first, then fewest tours, then the id. A function many others call and few tours
//! run is where a wrong answer would go furthest with the least to notice it. One function a name: a call by a method's
//! name reaches every method of that name (haro graph), so each is counted every caller of the name, and the first of
//! them stands for the rest -- on stzlib's library the first twenty were twenty classes' `Content`, 494 to 547 callers each.
//!
//! A MUTANT'S STATE, judged against a baseline walk of the same copy with no mutant on (each tour is walked once so, and a
//! tour whose verdict is not the logbook's is UNSTEADY: it judges no mutant):
//!   killed     a steady tour's verdict changed: a claim's state, the tour's own state or its ending (hung, broke)
//!   survived   reached, its value changed, and no steady tour's verdict changed
//!   inert      reached, and its value was of no kind it changes
//!   unreached  no tour's run reached the line, though each ran the function
//!   unjudged   no tour that ran it is steady, or the mutant's own call failed (haro.exe named TestoorMutant)
//!
//! Pure Zig: it links no language runtime. The walks are the runner's (testoor_runner.zig); this file chooses, rewrites and judges.

const std = @import("std");
const Allocator = std.mem.Allocator;
const T = @import("testoor_text.zig");
const J = @import("testoor_json.zig");
const G = @import("testoor_graph.zig");
const P = @import("testoor_probe.zig");

pub const call_name = "TestoorMutant";
pub const support_file = "_testoor_mutant.haro";
pub const on_var = "TESTOOR_MUTANT";
pub const log_var = "TESTOOR_MUTANT_LOG";

/// a return the mutation may wrap: its line, and where its expression begins and ends on it
pub const Span = struct { line: i64, from: usize, to: usize };
/// a return the mutation passes, and why
pub const Pass = struct { line: i64, why: []const u8 };
pub const Returns = struct { spans: []const Span, passed: []const Pass };

const keywords = [_][]const u8{
    "ok",     "end",     "next",    "done", "off",    "again", "but",  "else",  "elseif", "other", "catch",
    "case",   "on",      "if",      "for",  "while",  "return", "see", "give",  "load",   "func",  "def",
    "class",  "bye",     "exit",    "loop", "switch", "try",   "step", "to",    "in",     "package",
    "import", "private",
};

fn isKeyword(w: []const u8) bool {
    for (keywords) |k| {
        if (std.ascii.eqlIgnoreCase(w, k)) return true;
    }
    return false;
}

fn isWord(ch: u8) bool {
    return std.ascii.isAlphanumeric(ch) or ch == '_' or ch == '@' or ch == '$';
}

fn isBlankCh(ch: u8) bool {
    return ch == ' ' or ch == '\t' or ch == '\r';
}

/// where a line stands when it begins: inside a text (its quote), inside a comment block, or neither
const Lex = struct { q: u8 = 0, block: bool = false };

fn clean(st: Lex) bool {
    return st.q == 0 and !st.block;
}

/// the lexer moved over one line: a text may run on to the next line in the older syntax, and so may a comment block
fn advance(st: *Lex, line: []const u8) void {
    var i: usize = 0;
    while (i < line.len) : (i += 1) {
        const ch = line[i];
        if (st.block) {
            if (ch == '*' and i + 1 < line.len and line[i + 1] == '/') {
                st.block = false;
                i += 1;
            }
            continue;
        }
        if (st.q != 0) {
            if (ch == st.q) st.q = 0;
            continue;
        }
        switch (ch) {
            '"', '\'', '`' => st.q = ch,
            '#' => return,
            '/' => if (i + 1 < line.len) {
                if (line[i + 1] == '/') return;
                if (line[i + 1] == '*') {
                    st.block = true;
                    i += 1;
                }
            },
            else => {},
        }
    }
}

/// the first word of a line's code, or "" when it begins with no word
fn firstWord(line: []const u8) []const u8 {
    var i: usize = 0;
    while (i < line.len and isBlankCh(line[i])) i += 1;
    var j = i;
    while (j < line.len and isWord(line[j])) j += 1;
    return line[i..j];
}

/// the code a line begins with, its blanks skipped; "" for a blank line or a comment line
fn codeStart(line: []const u8) []const u8 {
    const t = std.mem.trimLeft(u8, line, " \t");
    const r = std.mem.trimRight(u8, t, " \t\r");
    if (r.len == 0 or r[0] == '#' or std.mem.startsWith(u8, r, "//") or std.mem.startsWith(u8, r, "/*")) return "";
    return r;
}

/// would a line that begins so continue the expression above it
fn continues(code: []const u8) bool {
    if (code.len == 0) return false;
    if (std.mem.indexOfScalar(u8, "+-*/%=<>&|^.,)]}([!", code[0]) != null) return true;
    const w = firstWord(code);
    return std.ascii.eqlIgnoreCase(w, "and") or std.ascii.eqlIgnoreCase(w, "or");
}

const Site = union(enum) { none, span: Span, pass: []const u8 };

/// A line that begins outside any text or comment block: a return the mutation may wrap, one it passes, or none.
/// `next` is the next line of code below it, "" when there is none.
fn site(line_in: []const u8, row: i64, next: []const u8) Site {
    const line = std.mem.trimRight(u8, line_in, "\r");
    var i: usize = 0;
    while (i < line.len and isBlankCh(line[i])) i += 1;
    // the probe's call stands before the first statement of a body (testoor_probe.zig): a copy may be probed
    if (std.mem.startsWith(u8, line[i..], P.hit_name ++ "(")) {
        var k = i + P.hit_name.len + 1;
        while (k < line.len and std.ascii.isDigit(line[k])) k += 1;
        if (k >= line.len or line[k] != ')') return .none;
        i = k + 1;
        while (i < line.len and isBlankCh(line[i])) i += 1;
    }
    var j = i;
    while (j < line.len and isWord(line[j])) j += 1;
    if (!std.ascii.eqlIgnoreCase(line[i..j], "return")) return .none;
    // the expression: from the first character after the word to the end of the line's code
    var q: u8 = 0;
    var depth: i64 = 0;
    var last: ?usize = null;
    var first: ?usize = null;
    var p = j;
    while (p < line.len) : (p += 1) {
        const ch = line[p];
        if (q != 0) {
            if (ch == q) q = 0;
            last = p;
            continue;
        }
        if (ch == '#') break;
        if (ch == '/' and p + 1 < line.len and line[p + 1] == '/') break;
        if (ch == '/' and p + 1 < line.len and line[p + 1] == '*') return .{ .pass = "a comment block begins on its line" };
        if (isBlankCh(ch)) continue;
        if (first == null) first = p;
        last = p;
        switch (ch) {
            '"', '\'', '`' => q = ch,
            '(', '[', '{' => depth += 1,
            ')', ']', '}' => depth -= 1,
            ';' => return .{ .pass = "a second statement stands on its line" },
            else => if (isWord(ch) and (p == 0 or !isWord(line[p - 1]))) {
                var e = p;
                while (e < line.len and isWord(line[e])) e += 1;
                const before: u8 = if (p > 0) line[p - 1] else ' ';
                if (before != '.' and before != ':' and isKeyword(line[p..e])) return .{ .pass = "a keyword follows it on its line" };
                last = e - 1;
                p = e - 1;
            },
        }
    }
    if (q != 0) return .{ .pass = "a text runs on past its line" };
    const f = first orelse return .none;
    const l = last orelse return .none;
    if (depth != 0) return .{ .pass = "its brackets close on another line" };
    if (std.mem.indexOfScalar(u8, "+-*/%,=<>&|^(!.", line[l]) != null) return .{ .pass = "an operator ends its line, so it runs on" };
    if (continues(next)) return .{ .pass = "the next line begins with what would continue it" };
    return .{ .span = .{ .line = row, .from = f, .to = l + 1 } };
}

/// The returns of the definition whose signature is on line `def_line`, up to line `end_line` (the line before the next
/// definition the graph knows in the file, or the file's last), stopping early at a line that begins a definition or a
/// class. A line is read with what the lines above it left open -- a text, a comment block.
pub fn returnsIn(a: Allocator, source: []const u8, def_line: i64, end_line: i64) !Returns {
    const ls = try P.cut(a, source);
    var spans: std.ArrayList(Span) = .empty;
    var passed: std.ArrayList(Pass) = .empty;
    const n: i64 = @intCast(ls.items.len);
    if (def_line < 1 or def_line > n) return .{ .spans = spans.items, .passed = passed.items };
    const last_row: i64 = @min(end_line, n);
    var st = Lex{};
    var row: i64 = def_line;
    while (row <= last_row) : (row += 1) {
        const at: usize = @intCast(row - 1);
        const line = ls.items[at];
        if (row > def_line and clean(st)) {
            const w = firstWord(line);
            if (std.ascii.eqlIgnoreCase(w, "func") or std.ascii.eqlIgnoreCase(w, "def") or std.ascii.eqlIgnoreCase(w, "class") or
                std.ascii.eqlIgnoreCase(w, "private") or std.ascii.eqlIgnoreCase(w, "package")) break;
            var nx: []const u8 = "";
            var k = at + 1;
            while (k < ls.items.len) : (k += 1) {
                nx = codeStart(ls.items[k]);
                if (nx.len > 0) break;
            }
            switch (site(line, row, nx)) {
                .none => {},
                .span => |s| try spans.append(a, s),
                .pass => |why| try passed.append(a, .{ .line = row, .why = why }),
            }
        }
        advance(&st, std.mem.trimRight(u8, line, "\r"));
    }
    return .{ .spans = spans.items, .passed = passed.items };
}

/// a span given its mutant's number
pub const Wrap = struct { line: i64, from: usize, to: usize, k: usize };

/// The source with each span's expression wrapped in the mutant's call, and the load of the mutants' file where `place`
/// says (testoor_probe.zig, joinWithLoad). At most one wrap a line; no line moves.
pub fn rewrite(a: Allocator, source: []const u8, wraps: []const Wrap, support_path: []const u8, place: P.Place) ![]u8 {
    const ls = try P.cut(a, source);
    for (wraps) |w| {
        if (w.line < 1 or w.line > @as(i64, @intCast(ls.items.len))) continue;
        const at: usize = @intCast(w.line - 1);
        const l = ls.items[at];
        if (w.to > l.len or w.from >= w.to) continue;
        ls.items[at] = try std.fmt.allocPrint(a, "{s}{s}(\"{d}\", {s}){s}", .{ l[0..w.from], call_name, w.k, l[w.from..w.to], l[w.to..] });
    }
    return P.joinWithLoad(a, ls, support_path, place);
}

/// The mutants' file: TestoorMutant, which answers its value unchanged unless TESTOOR_MUTANT names its number
pub fn supportSource(a: Allocator, crlf: bool) ![]u8 {
    const nl: []const u8 = if (crlf) "\r\n" else "\n";
    const body = [_][]const u8{
        "# Written by testoor mutants (TESTOOR_PROTOCOL_3.md section 6.11): each mutant is a return of this codebase whose value",
        "# is wrapped in TestoorMutant with its number. The value is answered unchanged unless the variable TESTOOR_MUTANT names",
        "# that number; then another value of the same kind is answered, and the first such call in the process appends one line",
        "# `[testoor mutant K changed KIND]` (or `inert`, for a kind it does not change) to the file TESTOOR_MUTANT_LOG names.",
        "",
        "func " ++ call_name ++ "(tK, xP)",
        "\tif not IsGlobal(\"$tTestoorMutantOn\")",
        "\t\t$tTestoorMutantOn = SysGet(\"" ++ on_var ++ "\")",
        "\t\t$tTestoorMutantLog = SysGet(\"" ++ log_var ++ "\")",
        "\t\t$bTestoorMutantSaid = false",
        "\tend",
        "\tif tK != $tTestoorMutantOn",
        "\t\treturn xP",
        "\tend",
        "\ttKind = Type(xP)",
        "\ttHow = \"changed\"",
        "\txR = xP",
        "\tif tKind = \"BOOLEAN\"",
        "\t\txR = not xP",
        "\telseif tKind = \"NUMBER\" or tKind = \"DECIMAL\"",
        "\t\ttry",
        "\t\t\txR = 1 - xP",
        "\t\tcatch",
        "\t\t\ttry",
        "\t\t\t\txR = 1.0f - xP",
        "\t\t\tcatch",
        "\t\t\t\ttHow = \"inert\"",
        "\t\t\tend",
        "\t\tend",
        "\telseif tKind = \"STRING\"",
        "\t\tif xP = \"\"",
        "\t\t\txR = \"~\"",
        "\t\telse",
        "\t\t\txR = \"\"",
        "\t\tend",
        "\telseif tKind = \"LIST\"",
        "\t\tif Len(xP) = 0",
        "\t\t\txR = [0]",
        "\t\telse",
        "\t\t\txR = []",
        "\t\tend",
        "\telse",
        "\t\ttHow = \"inert\"",
        "\tend",
        "\tif not $bTestoorMutantSaid",
        "\t\t$bTestoorMutantSaid = true",
        "\t\tif $tTestoorMutantLog != \"\"",
        "\t\t\thTestoorMutant = FOpen($tTestoorMutantLog, \"a\")",
        "\t\t\tFWrite(hTestoorMutant, \"[testoor mutant \" + tK + \" \" + tHow + \" \" + tKind + \"]\" + Char(10))",
        "\t\t\tFClose(hTestoorMutant)",
        "\t\tend",
        "\tend",
        "\treturn xR",
        "end",
    };
    var b = T.Buf.init(a);
    for (body) |l| {
        try b.s(l);
        try b.s(nl);
    }
    return b.done();
}

// ── which functions ──────────────────────────────────────────

/// one walked tour: its file and the ids it ran (the logbook's observed nodes)
pub const Ran = struct { file: []const u8, ran: []const []const u8 };

pub const Candidate = struct {
    id: []const u8,
    file: []const u8,
    line: i64,
    /// the distinct functions the graph says call it, itself left out
    callers: usize,
    /// the tours that ran it, in the logbook's order
    tours: []const []const u8,
};

/// The graph's functions the tours ran, at most `max_tours` tours each, most callers first, then fewest tours, then the id.
/// A file's own statements are no function; a node with no file or line cannot be rewritten, and is left out.
pub fn candidates(a: Allocator, g: G.Graph, runs: []const Ran, max_tours: usize) ![]Candidate {
    const ix = try G.ixOf(a, g);
    const ctx = G.IdCtx{ .fold = g.fold };
    var tours_of = std.HashMapUnmanaged([]const u8, std.ArrayList([]const u8), G.IdCtx, 80){};
    for (runs) |r| {
        for (r.ran) |id| {
            const at = g.indexOf(id) orelse continue;
            const key = g.nodes[at].id;
            const gop = try tours_of.getOrPutContext(a, key, ctx);
            if (!gop.found_existing) gop.value_ptr.* = .empty;
            var have = false;
            for (gop.value_ptr.items) |f| {
                if (std.mem.eql(u8, f, r.file)) have = true;
            }
            if (!have) try gop.value_ptr.append(a, r.file);
        }
    }
    var out: std.ArrayList(Candidate) = .empty;
    for (g.nodes) |n| {
        if (G.isTop(n) or n.file.len == 0 or n.line < 1) continue;
        const ts = tours_of.getContext(n.id, ctx) orelse continue;
        if (ts.items.len == 0 or ts.items.len > max_tours) continue;
        var froms = std.HashMapUnmanaged([]const u8, void, G.IdCtx, 80){};
        for (G.edgesInto(ix, g, n.id)) |k| {
            const from = g.edges[k].from;
            if (G.sameId(g.fold, from, n.id)) continue;
            try froms.putContext(a, from, {}, ctx);
        }
        try out.append(a, .{ .id = n.id, .file = n.file, .line = n.line, .callers = froms.count(), .tours = ts.items });
    }
    std.mem.sort(Candidate, out.items, {}, struct {
        fn lt(_: void, x: Candidate, y: Candidate) bool {
            if (x.callers != y.callers) return x.callers > y.callers;
            if (x.tours.len != y.tours.len) return x.tours.len < y.tours.len;
            return std.ascii.lessThanIgnoreCase(x.id, y.id);
        }
    }.lt);
    return out.items;
}

/// the line before the next definition the graph places in the same file below `line`, or the largest line there is
pub fn regionEnd(g: G.Graph, file: []const u8, line: i64) i64 {
    var end: i64 = std.math.maxInt(i64);
    for (g.nodes) |n| {
        if (G.isTop(n) or n.line <= line) continue;
        if (!std.mem.eql(u8, n.file, file)) continue;
        if (n.line - 1 < end) end = n.line - 1;
    }
    return end;
}

// ── a mutant judged ──────────────────────────────────────────

pub const State = enum {
    killed,
    survived,
    inert,
    unreached,
    unjudged,

    pub fn name(s: State) []const u8 {
        return @tagName(s);
    }
};

/// one walk of one steady tour with a mutant on: its verdict before and with the mutant, what the mutants' log holds, and
/// whether haro.exe named the mutant's own call in an error
pub const Walk = struct { tour: []const u8, was: []const u8, now: []const u8, log: []const u8 = "", own_error: bool = false };

pub const Verdict = struct {
    state: State,
    /// the tour that killed it, and its verdict before and after
    by: []const u8 = "",
    was: []const u8 = "",
    now: []const u8 = "",
    /// the kind of the value the mutant changed, or could not change
    kind: []const u8 = "",
    why: []const u8 = "",
};

fn logLine(a: Allocator, log: []const u8, k: usize, how: []const u8) !?[]const u8 {
    const head = try std.fmt.allocPrint(a, "[testoor mutant {d} {s} ", .{ k, how });
    const at = std.mem.indexOf(u8, log, head) orelse return null;
    const rest = log[at + head.len ..];
    const close = std.mem.indexOfScalar(u8, rest, ']') orelse return "";
    return rest[0..close];
}

/// The state of mutant `k` from the walks of its steady tours, in the order walked: the first whose verdict changed kills
/// it. `steady` is how many of the tours that ran its function walked steady at the baseline.
pub fn judge(a: Allocator, k: usize, steady: usize, walks: []const Walk) !Verdict {
    if (steady == 0) return .{ .state = .unjudged, .why = "no tour that ran its function walked as the logbook says with no mutant on" };
    var changed: ?[]const u8 = null;
    var inert: ?[]const u8 = null;
    for (walks) |w| {
        if (w.own_error) return .{ .state = .unjudged, .by = w.tour, .why = "the mutant's own call failed: haro.exe named " ++ call_name };
        if (!std.mem.eql(u8, w.was, w.now)) return .{ .state = .killed, .by = w.tour, .was = w.was, .now = w.now, .kind = (try logLine(a, w.log, k, "changed")) orelse "" };
        if (changed == null) changed = try logLine(a, w.log, k, "changed");
        if (inert == null) inert = try logLine(a, w.log, k, "inert");
    }
    if (changed) |kind| return .{ .state = .survived, .kind = kind };
    if (inert) |kind| return .{ .state = .inert, .kind = kind };
    return .{ .state = .unreached };
}

// ── the plan ─────────────────────────────────────────────────

/// `only`: the functions named to mutate (`--target`). Named, a function is taken whatever its number of tours and its
/// name, and `top` does not apply; a name no tour ran is listed in the plan's `missing`.
pub const Rule = struct { top: usize = 20, max_tours: usize = 3, sites: usize = 4, only: []const []const u8 = &.{} };
/// a tour of the logbook: its file, its verdict in one line and its wall time
pub const TourRow = struct { file: []const u8, verdict: []const u8, wall_ms: f64 };
pub const Mutant = struct { k: usize, target: []const u8, file: []const u8, line: i64, from: usize, to: usize, text: []const u8, tours: []const []const u8 };
pub const Target = struct { c: Candidate, returns: usize, mutants: usize, passed: usize };
pub const Passed = struct { target: []const u8, file: []const u8, line: i64, why: []const u8 };
/// a source the plan wraps returns in
pub const Src = struct { file: []const u8, text: []const u8 };

pub const Plan = struct {
    subject: []const u8,
    logbook: []const u8,
    seed: f64,
    rule: Rule,
    /// the functions the tours ran under at most `max_tours` tours each
    candidates: usize,
    /// of those, how many were read before `top` had a mutant
    looked: usize,
    /// and how many were left because a function of their name stood before them
    same_name: usize = 0,
    /// the functions `only` names that no tour ran, or that the graph does not hold
    missing: []const []const u8 = &.{},
    no_return: usize,
    unread: usize,
    targets: []const Target,
    mutants: []const Mutant,
    passed: []const Passed,
    /// the tours a mutant names, in the logbook's order
    tours: []const TourRow,
    /// the sources the mutants stand in, as read
    sources: []const Src,
};

/// reads a source by the path the graph gives it; null when it cannot be read
pub const Reader = struct {
    ctx: *const anyopaque,
    read: *const fn (ctx: *const anyopaque, a: Allocator, file: []const u8) ?[]const u8,
};

/// The plan of a mutation over the walk a logbook holds, against the graph it was judged against: the candidates in their
/// order, each read until `top` of them have a return a call can wrap, up to `sites` returns each.
pub fn plan(a: Allocator, g: G.Graph, log: J.Value, log_file: []const u8, rule: Rule, reader: Reader) !Plan {
    var runs: std.ArrayList(Ran) = .empty;
    var rows: std.ArrayList(TourRow) = .empty;
    const no_tours: []const J.Value = &.{};
    for (if (log.get("tours")) |tv| tv.items() else no_tours) |t| {
        const file = if (t.get("file")) |x| x.str_() else "";
        var ran: std.ArrayList([]const u8) = .empty;
        if (t.get("nodes")) |nv| for (nv.items()) |n| {
            if (!std.mem.eql(u8, if (n.get("evidence")) |x| x.str_() else "", "observed")) continue;
            try ran.append(a, if (n.get("id")) |x| x.str_() else "");
        };
        try runs.append(a, .{ .file = file, .ran = ran.items });
        try rows.append(a, .{ .file = file, .verdict = try signatureOf(a, t), .wall_ms = if (t.get("wall_ms")) |x| x.num_() else 0 });
    }
    const named_only = rule.only.len > 0;
    const every = try candidates(a, g, runs.items, if (named_only) std.math.maxInt(usize) else rule.max_tours);
    var cands = every;
    var missing: std.ArrayList([]const u8) = .empty;
    if (named_only) {
        var kept: std.ArrayList(Candidate) = .empty;
        for (every) |c| {
            for (rule.only) |o| {
                if (G.sameId(g.fold, c.id, o)) {
                    try kept.append(a, c);
                    break;
                }
            }
        }
        for (rule.only) |o| {
            var found = false;
            for (kept.items) |c| {
                if (G.sameId(g.fold, c.id, o)) found = true;
            }
            if (!found) try missing.append(a, o);
        }
        cands = kept.items;
    }
    var muts: std.ArrayList(Mutant) = .empty;
    var tgts: std.ArrayList(Target) = .empty;
    var passes: std.ArrayList(Passed) = .empty;
    var srcs: std.ArrayList(Src) = .empty;
    var read = std.StringHashMap([]const u8).init(a);
    var p = Plan{ .subject = g.subject, .logbook = log_file, .seed = if (log.get("seed")) |x| x.num_() else 0, .rule = rule, .candidates = cands.len, .looked = 0, .no_return = 0, .unread = 0, .targets = &.{}, .mutants = &.{}, .passed = &.{}, .tours = &.{}, .sources = &.{} };
    var names = std.StringHashMap(void).init(a);
    for (cands) |c| {
        if (!named_only and tgts.items.len >= rule.top) break;
        // one function a name: the callers of a method's name are every method's of that name
        const short = try T.lowerAscii(a, if (std.mem.lastIndexOfScalar(u8, c.id, '.')) |d| c.id[d + 1 ..] else c.id);
        if (!named_only and names.contains(short)) {
            p.same_name += 1;
            continue;
        }
        p.looked += 1;
        const src = read.get(c.file) orelse blk: {
            const text = reader.read(reader.ctx, a, c.file) orelse {
                p.unread += 1;
                continue;
            };
            try read.put(c.file, text);
            break :blk text;
        };
        const r = try returnsIn(a, src, c.line, regionEnd(g, c.file, c.line));
        for (r.passed) |x| try passes.append(a, .{ .target = c.id, .file = c.file, .line = x.line, .why = x.why });
        if (r.spans.len == 0) {
            p.no_return += 1;
            continue;
        }
        var have = false;
        for (srcs.items) |s| {
            if (std.mem.eql(u8, s.file, c.file)) have = true;
        }
        if (!have) try srcs.append(a, .{ .file = c.file, .text = src });
        const take = @min(rule.sites, r.spans.len);
        const ls = try P.cut(a, src);
        for (r.spans[0..take]) |s| {
            const line = std.mem.trimRight(u8, ls.items[@intCast(s.line - 1)], "\r");
            try muts.append(a, .{ .k = muts.items.len + 1, .target = c.id, .file = c.file, .line = s.line, .from = s.from, .to = s.to, .text = line[s.from..s.to], .tours = c.tours });
        }
        try tgts.append(a, .{ .c = c, .returns = r.spans.len, .mutants = take, .passed = r.passed.len });
        try names.put(short, {});
    }
    var named = std.StringHashMap(void).init(a);
    for (muts.items) |m| for (m.tours) |f| try named.put(f, {});
    var used: std.ArrayList(TourRow) = .empty;
    for (rows.items) |r| if (named.contains(r.file)) try used.append(a, r);
    p.targets = tgts.items;
    p.mutants = muts.items;
    p.missing = missing.items;
    p.passed = passes.items;
    p.tours = used.items;
    p.sources = srcs.items;
    return p;
}

/// each source of the plan with its mutants' returns wrapped and the load of the mutants' file, which stands at the root
/// the graph's paths start from
pub fn copies(a: Allocator, p: Plan) ![]const Src {
    var out: std.ArrayList(Src) = .empty;
    for (p.sources) |s| {
        var wraps: std.ArrayList(Wrap) = .empty;
        for (p.mutants) |m| {
            if (std.mem.eql(u8, m.file, s.file)) try wraps.append(a, .{ .line = m.line, .from = m.from, .to = m.to, .k = m.k });
        }
        try out.append(a, .{ .file = s.file, .text = try rewrite(a, s.text, wraps.items, try P.relPath(a, std.fs.path.dirname(s.file) orelse "", support_file), P.placeFor(s.file)) });
    }
    return out.items;
}

/// the mutants' file takes the line ends of the sources it is loaded by
pub fn planCrlf(p: Plan) bool {
    for (p.sources) |s| {
        if (std.mem.indexOf(u8, s.text, "\r\n") != null) return true;
    }
    return false;
}

pub fn planJson(a: Allocator, p: Plan) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"mutants\",\"protocol\":3,\"subject\":");
    try b.js(p.subject);
    try b.s(",\"logbook\":");
    try b.js(p.logbook);
    try b.s(",\"seed\":");
    try b.num(p.seed);
    try b.s(",\"rule\":{\"top\":");
    try b.int(@intCast(p.rule.top));
    try b.s(",\"max_tours\":");
    try b.int(@intCast(p.rule.max_tours));
    try b.s(",\"sites\":");
    try b.int(@intCast(p.rule.sites));
    if (p.rule.only.len > 0) {
        try b.s(",\"only\":[");
        for (p.rule.only, 0..) |o, k| {
            if (k > 0) try b.c(',');
            try b.js(o);
        }
        try b.c(']');
    }
    try b.s("},\"candidates\":");
    try b.int(@intCast(p.candidates));
    try b.s(",\"looked\":");
    try b.int(@intCast(p.looked));
    try b.s(",\"same_name\":");
    try b.int(@intCast(p.same_name));
    try b.s(",\"no_return\":");
    try b.int(@intCast(p.no_return));
    try b.s(",\"unread\":");
    try b.int(@intCast(p.unread));
    if (p.rule.only.len > 0) {
        try b.s(",\"missing\":[");
        for (p.missing, 0..) |o, k| {
            if (k > 0) try b.c(',');
            try b.js(o);
        }
        try b.c(']');
    }
    try b.s(",\"targets\":[");
    for (p.targets, 0..) |t, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"id\":");
        try b.js(t.c.id);
        try b.s(",\"file\":");
        try b.js(t.c.file);
        try b.s(",\"line\":");
        try b.int(t.c.line);
        try b.s(",\"callers\":");
        try b.int(@intCast(t.c.callers));
        try b.s(",\"tours\":");
        try b.int(@intCast(t.c.tours.len));
        try b.s(",\"returns\":");
        try b.int(@intCast(t.returns));
        try b.s(",\"mutants\":");
        try b.int(@intCast(t.mutants));
        try b.s(",\"passed\":");
        try b.int(@intCast(t.passed));
        try b.c('}');
    }
    try b.s("],\"mutants\":[");
    for (p.mutants, 0..) |m, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"k\":");
        try b.int(@intCast(m.k));
        try b.s(",\"target\":");
        try b.js(m.target);
        try b.s(",\"file\":");
        try b.js(m.file);
        try b.s(",\"line\":");
        try b.int(m.line);
        try b.s(",\"text\":");
        try b.js(m.text);
        try b.s(",\"tours\":[");
        for (m.tours, 0..) |f, j| {
            if (j > 0) try b.c(',');
            try b.js(f);
        }
        try b.s("]}");
    }
    try b.s("],\"passed\":[");
    for (p.passed, 0..) |x, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"target\":");
        try b.js(x.target);
        try b.s(",\"file\":");
        try b.js(x.file);
        try b.s(",\"line\":");
        try b.int(x.line);
        try b.s(",\"why\":");
        try b.js(x.why);
        try b.c('}');
    }
    try b.s("],\"tours\":[");
    for (p.tours, 0..) |r, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"file\":");
        try b.js(r.file);
        try b.s(",\"verdict\":");
        try b.js(r.verdict);
        try b.s(",\"wall_ms\":");
        try b.num(r.wall_ms);
        try b.c('}');
    }
    try b.s("]}\n");
    return b.done();
}

// ── the record ───────────────────────────────────────────────

/// a tour walked with no mutant on: steady when its verdict is the logbook's
pub const BaseRow = struct { file: []const u8, steady: bool, was: []const u8, now: []const u8, wall_ms: f64 };
pub const Judged = struct { k: i64, target: []const u8, file: []const u8, line: i64, text: []const u8, walked: usize, v: Verdict };

pub fn countsOf(judged: []const Judged) [5]usize {
    var n = [_]usize{0} ** 5;
    for (judged) |j| n[@intFromEnum(j.v.state)] += 1;
    return n;
}

/// The mutation record: the baseline, the counts, each mutant's state, and a finding in the court's rule shape for each
/// survivor
pub fn recordJson(a: Allocator, subject: []const u8, plan_file: []const u8, bases: []const BaseRow, judged: []const Judged) ![]u8 {
    var b = T.Buf.init(a);
    try b.s("{\"testoor\":\"mutation\",\"protocol\":3,\"subject\":");
    try b.js(subject);
    try b.s(",\"plan\":");
    try b.js(plan_file);
    try b.s(",\"tours\":[");
    for (bases, 0..) |bs, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"file\":");
        try b.js(bs.file);
        try b.s(",\"steady\":");
        try b.s(if (bs.steady) "true" else "false");
        try b.s(",\"was\":");
        try b.js(bs.was);
        try b.s(",\"now\":");
        try b.js(bs.now);
        try b.s(",\"wall_ms\":");
        try b.num(bs.wall_ms);
        try b.c('}');
    }
    const counts = countsOf(judged);
    try b.s("],\"counts\":{");
    inline for (std.meta.fields(State), 0..) |f, k| {
        if (k > 0) try b.c(',');
        try b.js(f.name);
        try b.c(':');
        try b.int(@intCast(counts[f.value]));
    }
    try b.s("},\"mutants\":[");
    for (judged, 0..) |j, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"k\":");
        try b.int(j.k);
        try b.s(",\"target\":");
        try b.js(j.target);
        try b.s(",\"file\":");
        try b.js(j.file);
        try b.s(",\"line\":");
        try b.int(j.line);
        try b.s(",\"text\":");
        try b.js(j.text);
        try b.s(",\"state\":");
        try b.js(j.v.state.name());
        try b.s(",\"walked\":");
        try b.int(@intCast(j.walked));
        if (j.v.by.len > 0) {
            try b.s(",\"by\":");
            try b.js(j.v.by);
        }
        if (j.v.state == .killed) {
            try b.s(",\"was\":");
            try b.js(j.v.was);
            try b.s(",\"now\":");
            try b.js(j.v.now);
        }
        if (j.v.kind.len > 0) {
            try b.s(",\"kind\":");
            try b.js(j.v.kind);
        }
        if (j.v.why.len > 0) {
            try b.s(",\"why\":");
            try b.js(j.v.why);
        }
        try b.c('}');
    }
    try b.s("],\"findings\":[");
    var nf: usize = 0;
    for (judged) |j| {
        if (j.v.state != .survived) continue;
        if (nf > 0) try b.c(',');
        nf += 1;
        try b.s("{\"rule\":\"testoor-mutant-survived\",\"subject\":");
        try b.js(j.target);
        try b.s(",\"where\":");
        try b.js(try std.fmt.allocPrint(a, "{s}:{d}", .{ j.file, j.line }));
        try b.s(",\"severity\":\"warning\",\"message\":");
        try b.js(try std.fmt.allocPrint(a, "line {d} answers another {s} when mutant {d} is on (`{s}`), and none of the {d} tour(s) that ran {s} changed its verdict: no claim of theirs depends on what this return answers", .{ j.line, j.v.kind, j.k, j.text, j.walked, j.target }));
        try b.c('}');
    }
    try b.s("]}\n");
    return b.done();
}

/// A tour's verdict in one line, from the logbook's JSON, as the runner's `signature` writes it from a walk
/// (testoor_runner.zig): the state and the ending, then the first three letters of every claim's state.
pub fn signatureOf(a: Allocator, tour: J.Value) ![]u8 {
    var b = T.Buf.init(a);
    try b.s(if (tour.get("state")) |x| x.str_() else "");
    try b.c('/');
    try b.s(if (tour.get("end")) |x| x.str_() else "");
    if (tour.get("stops")) |sv| for (sv.items()) |st| {
        if (st.get("claims")) |cv| for (cv.items()) |cl| {
            const s = if (cl.get("state")) |x| x.str_() else "";
            try b.c(',');
            try b.s(s[0..@min(3, s.len)]);
        };
    };
    return b.done();
}

// ── tests ────────────────────────────────────────────────────

const testing = std.testing;

test "a return whose expression is whole on its line is a span; one that may run on is passed, and named" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const src =
        "func F(nX)\n" ++ //  1
        "\tif nX = 0\n" ++ //  2
        "\t\treturn 0 # none\n" ++ //  3
        "\tend\n" ++ //  4
        "\treturn nX * 2\n" ++ //  5
        "\treturn [ 1,\n" ++ //  6
        "\t\t2 ]\n" ++ //  7
        "\treturn nX +\n" ++ //  8
        "\t\t1\n" ++ //  9
        "\treturn nX\n" ++ // 10
        "\t\t+ 1\n" ++ // 11
        "\treturn \"a; b\" + Upper(\"(\")\n" ++ // 12
        "\treturn 1; x = 2\n" ++ // 13
        "\treturn 1 ok\n" ++ // 14
        "\treturn\n" ++ // 15
        "\treturn This.Next(:in)\n" ++ // 16
        "\ttX = \"text\n" ++ // 17
        "return 9\"\n" ++ // 18
        "\t/* a block\n" ++ // 19
        "\treturn 8 */\n" ++ // 20
        "\tTestoorProbeHit(4) return @aItems # probed\n" ++ // 21
        "func G()\n" ++ // 22
        "\treturn 5\n"; // 23
    const r = try returnsIn(a, src, 1, 99);
    try testing.expectEqual(@as(usize, 5), r.spans.len);
    try testing.expectEqual(@as(i64, 3), r.spans[0].line);
    try testing.expectEqualStrings("0", "\t\treturn 0 # none"[r.spans[0].from..r.spans[0].to]);
    try testing.expectEqualStrings("nX * 2", "\treturn nX * 2"[r.spans[1].from..r.spans[1].to]);
    try testing.expectEqual(@as(i64, 12), r.spans[2].line);
    try testing.expectEqual(@as(i64, 16), r.spans[3].line);
    try testing.expectEqual(@as(i64, 21), r.spans[4].line);
    const l21 = "\tTestoorProbeHit(4) return @aItems # probed";
    try testing.expectEqualStrings("@aItems", l21[r.spans[4].from..r.spans[4].to]);
    try testing.expectEqual(@as(usize, 5), r.passed.len);
    try testing.expectEqualStrings("its brackets close on another line", r.passed[0].why);
    try testing.expectEqualStrings("an operator ends its line, so it runs on", r.passed[1].why);
    try testing.expectEqualStrings("the next line begins with what would continue it", r.passed[2].why);
    try testing.expectEqualStrings("a second statement stands on its line", r.passed[3].why);
    try testing.expectEqualStrings("a keyword follows it on its line", r.passed[4].why);
    // the next definition ends the region, whatever end_line says
    for (r.spans) |s| try testing.expect(s.line < 22);
}

test "the wrap changes no line but its own, and the load goes where the probe's goes" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const src = "func F(nX)\r\n\treturn nX * 2 # twice\r\nend\r\n";
    const r = try returnsIn(a, src, 1, 99);
    try testing.expectEqual(@as(usize, 1), r.spans.len);
    const w = [_]Wrap{.{ .line = r.spans[0].line, .from = r.spans[0].from, .to = r.spans[0].to, .k = 7 }};
    try testing.expectEqualStrings("func F(nX)\r\n\treturn TestoorMutant(\"7\", nX * 2) # twice\r\nend\r\nload \"../_testoor_mutant.haro\"\r\n", try rewrite(a, src, &w, "../_testoor_mutant.haro", .last_line));
    try testing.expectEqualStrings("load \"m.haro\" func F(nX)\r\n\treturn TestoorMutant(\"7\", nX * 2) # twice\r\nend\r\n", try rewrite(a, src, &w, "m.haro", .first_line));
}

test "the candidates: functions the tours ran, at most max_tours tours, most callers first, a file's own statements left out" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const g = try G.fromValue(a, try J.parse(a,
        \\{"testoor":"graph","protocol":2,"subject":"s","fold":"ascii","nodes":[
        \\{"id":"<top>:m.haro","name":"<top>","kind":"top","file":"m.haro","line":0},
        \\{"id":"Hub","name":"Hub","file":"m.haro","line":1},{"id":"Leaf","name":"Leaf","file":"m.haro","line":5},
        \\{"id":"A","name":"A","file":"m.haro","line":9},{"id":"B","name":"B","file":"m.haro","line":12},
        \\{"id":"Wide","name":"Wide","file":"m.haro","line":15}],
        \\"edges":[{"from":"A","to":"Hub"},{"from":"B","to":"Hub"},{"from":"<top>:m.haro","to":"Hub"},{"from":"Hub","to":"Hub"},
        \\{"from":"A","to":"Leaf"},{"from":"A","to":"Wide"},{"from":"B","to":"Wide"},{"from":"Hub","to":"Wide"}]}
    ));
    const runs = [_]Ran{
        .{ .file = "t1", .ran = &.{ "hub", "Leaf", "Wide", "<top>:m.haro" } },
        .{ .file = "t2", .ran = &.{ "Wide", "A" } },
        .{ .file = "t3", .ran = &.{"Wide"} },
    };
    const c = try candidates(a, g, &runs, 2);
    // Wide ran under three tours, over the bound; Hub has three callers (itself left out), Leaf one, A none
    try testing.expectEqual(@as(usize, 3), c.len);
    try testing.expectEqualStrings("Hub", c[0].id);
    try testing.expectEqual(@as(usize, 3), c[0].callers);
    try testing.expectEqualStrings("Leaf", c[1].id);
    try testing.expectEqualStrings("A", c[2].id);
    try testing.expectEqual(@as(i64, 8), regionEnd(g, "m.haro", 5));
    try testing.expectEqual(@as(i64, std.math.maxInt(i64)), regionEnd(g, "m.haro", 15));
}

test "a function named with --target is taken whatever its tours, and a name no tour ran is missing" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const g = try G.fromValue(a, try J.parse(a,
        \\{"testoor":"graph","protocol":2,"subject":"s","fold":"ascii","nodes":[
        \\{"id":"Hub","name":"Hub","file":"m.haro","line":1},{"id":"Leaf","name":"Leaf","file":"m.haro","line":5},
        \\{"id":"Wide","name":"Wide","file":"m.haro","line":9}],
        \\"edges":[{"from":"Leaf","to":"Hub"},{"from":"Wide","to":"Hub"}]}
    ));
    const log = try J.parse(a,
        \\{"seed":7,"tours":[
        \\{"file":"t1","state":"kept","ending":"finished","nodes":[{"id":"hub","evidence":"observed"},{"id":"wide","evidence":"observed"}]},
        \\{"file":"t2","state":"kept","ending":"finished","nodes":[{"id":"wide","evidence":"observed"}]},
        \\{"file":"t3","state":"kept","ending":"finished","nodes":[{"id":"wide","evidence":"observed"}]},
        \\{"file":"t4","state":"kept","ending":"finished","nodes":[{"id":"wide","evidence":"observed"}]}]}
    );
    const Src1 = struct {
        fn read(_: *const anyopaque, _: Allocator, file: []const u8) ?[]const u8 {
            if (!std.mem.eql(u8, file, "m.haro")) return null;
            return "func Hub\n\treturn 1\nend\n\nfunc Leaf\n\treturn 2\nend\n\nfunc Wide\n\treturn 3\nend\n";
        }
    };
    const dummy: u8 = 0;
    const reader = Reader{ .ctx = @ptrCast(&dummy), .read = Src1.read };
    // unnamed: Wide ran under four tours, over the bound of three, and is no candidate
    const p0 = try plan(a, g, log, "log.json", .{}, reader);
    for (p0.mutants) |m| try testing.expect(!std.mem.eql(u8, m.target, "Wide"));
    // named: Wide is taken though four tours ran it, and the name no tour ran is missing
    const p = try plan(a, g, log, "log.json", .{ .only = &.{ "wide", "Nope" } }, reader);
    try testing.expectEqual(@as(usize, 1), p.mutants.len);
    try testing.expectEqualStrings("Wide", p.mutants[0].target);
    try testing.expectEqual(@as(i64, 10), p.mutants[0].line);
    try testing.expectEqual(@as(usize, 4), p.mutants[0].tours.len);
    try testing.expectEqual(@as(usize, 1), p.missing.len);
    try testing.expectEqualStrings("Nope", p.missing[0]);
    const j = try planJson(a, p);
    try testing.expect(std.mem.indexOf(u8, j, "\"only\":[\"wide\",\"Nope\"]") != null);
    try testing.expect(std.mem.indexOf(u8, j, "\"missing\":[\"Nope\"]") != null);
    // an unnamed plan writes neither key, so a plan of before is written as it was
    const j0 = try planJson(a, p0);
    try testing.expect(std.mem.indexOf(u8, j0, "\"only\"") == null and std.mem.indexOf(u8, j0, "\"missing\"") == null);
}

test "a mutant is killed by the first steady tour whose verdict changed, survives when reached and changed, else inert or unreached" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const kept = "kept/finished,kep,kep";
    const killed = try judge(a, 3, 2, &.{
        .{ .tour = "t1", .was = kept, .now = kept, .log = "[testoor mutant 3 changed NUMBER]\n" },
        .{ .tour = "t2", .was = kept, .now = "diverged/finished,kep,div", .log = "[testoor mutant 3 changed NUMBER]\n" },
    });
    try testing.expectEqual(State.killed, killed.state);
    try testing.expectEqualStrings("t2", killed.by);
    try testing.expectEqualStrings("NUMBER", killed.kind);
    const survived = try judge(a, 3, 1, &.{.{ .tour = "t1", .was = kept, .now = kept, .log = "[testoor mutant 3 changed LIST]\n" }});
    try testing.expectEqual(State.survived, survived.state);
    try testing.expectEqualStrings("LIST", survived.kind);
    const inert = try judge(a, 3, 1, &.{.{ .tour = "t1", .was = kept, .now = kept, .log = "[testoor mutant 3 inert OBJECT]\n" }});
    try testing.expectEqual(State.inert, inert.state);
    // another mutant's line is not this one's
    const unreached = try judge(a, 3, 1, &.{.{ .tour = "t1", .was = kept, .now = kept, .log = "[testoor mutant 13 changed LIST]\n" }});
    try testing.expectEqual(State.unreached, unreached.state);
    try testing.expectEqual(State.unjudged, (try judge(a, 3, 0, &.{})).state);
    const own = try judge(a, 3, 1, &.{.{ .tour = "t1", .was = kept, .now = "broke/broke", .own_error = true }});
    try testing.expectEqual(State.unjudged, own.state);
}

test "a tour's verdict read from the logbook's JSON" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const t = try J.parse(a,
        \\{"file":"t","state":"diverged","end":"finished","stops":[{"line":3,"claims":[{"state":"kept"},{"state":"diverged"}]},{"line":9,"claims":[]},{"line":12,"claims":[{"state":"unreached"}]}]}
    );
    try testing.expectEqualStrings("diverged/finished,kep,div,unr", try signatureOf(a, t));
}

test "the mutants' file answers the value unchanged unless its number is on" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const s = try supportSource(a, false);
    try testing.expect(std.mem.indexOf(u8, s, "func TestoorMutant(tK, xP)\n") != null);
    try testing.expect(std.mem.indexOf(u8, s, "\tif tK != $tTestoorMutantOn\n\t\treturn xP\n\tend\n") != null);
}
