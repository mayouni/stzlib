//! Testoor core -- THE HARO FACE's reader (P3.6, TESTOOR_PROTOCOL_3.md section 6).
//!
//! Reading a tour's source into the record the judge reads was the Ring face's work, in Ring. Since the Principal ruled
//! that no new code is written in the retired language (PRINCIPAL-NORING-01, 2026-11-09) and the estate's tests are
//! written in Haro, the face for `.haro` tours lives here, in the core, so the native runner walks them with no other
//! language involved.
//!
//! A `.haro` guard is NARRATED: `Scenario("...")` opens a stop and `Then("...", got, wanted)` is a claim of the stop in
//! progress; it prints `SCENARIO: <title>` and `  THEN  <claim>  [PASS]` or `[FAIL]`, the lines the judge already
//! reads. The rules:
//!
//!   * a stop is a line that begins with `Scenario(` whose first argument is ONE text literal; a claim, a line that
//!     begins with `Then(` likewise. A claim whose text is built at run time (`Then("a" + x, ...)`) is counted in
//!     `asserts` but not recorded: the judge adds it when its verdict line is printed, so it is never guessed
//!   * claims are read at the top level and inside the file's own functions, never inside a HELPER's body: a
//!     function named Then, Scenario, Summary, Chk, ChkEq or Sec, or one whose body prints `[PASS]`, `[FAIL]` or
//!     `[OK]` -- that is the verdict's shape, not a claim of the file. A class body is not read either
//!   * a line that begins with `#` is a comment; a claim before any stop opens the stop `(the tour)`
//!   * an EXPECTED RESULT WRITTEN IN THE CODE is a claim too (a promise, as the reference reader read it): a line
//!     `#--> 20` promises that the code above it prints 20, and `? Total(v) #--> 20` says both on one line. The
//!     promises of a file are one stop, `(the file)`, judged in order against what the tour printed; a file that holds
//!     them and no `Scenario(` is of dialect `promises`
//!   * a file with no `Scenario(` and no `Then(` is of dialect `unknown`, and a self-describing one is judged from
//!     the `[testoor ...]` lines it prints, as before
//!
//! Imports no other language.

const std = @import("std");
const T = @import("testoor_text.zig");
const V = @import("testoor_verdict.zig");

const Allocator = std.mem.Allocator;
const Buf = T.Buf;

pub const Read = struct { record: V.Record, lines: usize };

fn trimWs(s: []const u8) []const u8 {
    return std.mem.trim(u8, s, " \t\r");
}

fn startsCi(s: []const u8, prefix: []const u8) bool {
    return s.len >= prefix.len and std.ascii.eqlIgnoreCase(s[0..prefix.len], prefix);
}

/// the name after `func `, up to its parenthesis or a space
fn funcName(t: []const u8) []const u8 {
    const rest = trimWs(t[5..]);
    var n: usize = 0;
    while (n < rest.len and rest[n] != '(' and rest[n] != ' ' and rest[n] != '\t') n += 1;
    return rest[0..n];
}

/// the text of a call's first argument when it is ONE literal -- `"..."` or `'...'` followed by `,` or `)` -- else null
fn literalArg(t: []const u8, call_len: usize) ?[]const u8 {
    var i = call_len;
    while (i < t.len and (t[i] == ' ' or t[i] == '\t')) i += 1;
    if (i >= t.len or (t[i] != '"' and t[i] != '\'')) return null;
    const q = t[i];
    const start = i + 1;
    const end = std.mem.indexOfScalarPos(u8, t, start, q) orelse return null;
    var j = end + 1;
    while (j < t.len and (t[j] == ' ' or t[j] == '\t')) j += 1;
    if (j >= t.len or (t[j] != ',' and t[j] != ')')) return null;
    return t[start..end];
}

const helper_names = [_][]const u8{ "then", "scenario", "summary", "chk", "chkeq", "sec" };

fn isHelperName(name: []const u8) bool {
    for (helper_names) |h| if (std.ascii.eqlIgnoreCase(h, name)) return true;
    return false;
}

fn printsVerdict(t: []const u8) bool {
    return std.mem.indexOf(u8, t, "[PASS]") != null or std.mem.indexOf(u8, t, "[FAIL]") != null or std.mem.indexOf(u8, t, "[OK]") != null;
}

const Stop = struct { title: []const u8, line: i64, claims: std.ArrayList(V.RClaim) = .empty };

fn isNameChar(ch: u8) bool {
    return std.ascii.isAlphanumeric(ch) or ch == '_' or ch == '@';
}

/// The names a tour's source CALLS, for impact's selection (TESTOOR_PROTOCOL_2.md section 5, a tour's `names`): every
/// identifier followed by `(` in code -- a function, or a method after a dot -- in the order first met, each once under an
/// ASCII fold, as the Haro graph folds. A string, a `#` or `//` comment and a `/* */` block are not code. A name the tour
/// only defines is a name it calls too, when its body calls it; that over-selects, and a selection may, never under.
/// The names a test in ANOTHER LANGUAGE may call: every word of its text, a word being a letter or `_` followed by
/// letters, digits and `_`, in the order first met, each once, as it is spelled. A byte above 127 is a letter: a name
/// such as `prix_été` is written in UTF-8 with such bytes, and is one word. No string and no comment is left out,
/// because which characters open one is the language's own rule, and Haro's rule read on another language's text misses
/// names: `//` begins a comment in Haro and divides in Python. A word in a comment selects a test that a change does not
/// concern; a selection may over-select, never under (TESTOOR_PROTOCOL_3.md section 6.23).
fn wordByte(ch: u8) bool {
    return std.ascii.isAlphanumeric(ch) or ch == '_' or ch >= 0x80;
}

pub fn wordsOf(a: Allocator, source: []const u8) ![]const []const u8 {
    var out: std.ArrayList([]const u8) = .empty;
    var seen = std.StringHashMap(void).init(a);
    var i: usize = 0;
    while (i < source.len) {
        const ch = source[i];
        if (!(std.ascii.isAlphabetic(ch) or ch == '_' or ch >= 0x80)) {
            // a digit run is no word, and neither is what follows it without a break
            if (std.ascii.isDigit(ch)) {
                while (i < source.len and wordByte(source[i])) i += 1;
            } else i += 1;
            continue;
        }
        var j = i;
        while (j < source.len and wordByte(source[j])) j += 1;
        const w = source[i..j];
        if (!seen.contains(w)) {
            try seen.put(w, {});
            try out.append(a, w);
        }
        i = j;
    }
    return out.items;
}

pub fn namesOf(a: Allocator, source: []const u8) ![]const []const u8 {
    var out: std.ArrayList([]const u8) = .empty;
    var seen = std.StringHashMap(void).init(a);
    var in_block = false;
    var it = std.mem.splitScalar(u8, source, '\n');
    while (it.next()) |line| {
        var q: u8 = 0;
        var i: usize = 0;
        while (i < line.len) : (i += 1) {
            const ch = line[i];
            if (in_block) {
                if (ch == '*' and i + 1 < line.len and line[i + 1] == '/') {
                    in_block = false;
                    i += 1;
                }
                continue;
            }
            if (q != 0) {
                if (ch == q) q = 0;
                continue;
            }
            if (ch == '"' or ch == '\'' or ch == '`') {
                q = ch;
                continue;
            }
            if (ch == '#') break;
            if (ch == '/' and i + 1 < line.len and line[i + 1] == '/') break;
            if (ch == '/' and i + 1 < line.len and line[i + 1] == '*') {
                in_block = true;
                i += 1;
                continue;
            }
            if (!(std.ascii.isAlphabetic(ch) or ch == '_' or ch == '@') or (i > 0 and isNameChar(line[i - 1]))) continue;
            var j = i;
            while (j < line.len and isNameChar(line[j])) j += 1;
            var k = j;
            while (k < line.len and (line[k] == ' ' or line[k] == '\t')) k += 1;
            if (k < line.len and line[k] == '(') {
                const w = line[i..j];
                const key = try T.lowerAscii(a, w);
                if (!seen.contains(key)) {
                    try seen.put(key, {});
                    try out.append(a, w);
                }
            }
            i = j - 1;
        }
    }
    return out.items;
}

/// a `.haro` tour's source read into the record the judge reads
pub fn readHaro(a: Allocator, file: []const u8, source: []const u8) !Read {
    const text = try T.removeCr(a, source);
    var lines = try T.splitLines(a, text);
    if (lines.len > 0 and lines[lines.len - 1].len == 0) lines = lines[0 .. lines.len - 1];

    // pass 1: which of the file's functions are helpers
    var helpers: std.ArrayList([]const u8) = .empty;
    var i: usize = 0;
    while (i < lines.len) : (i += 1) {
        const t = trimWs(lines[i]);
        if (!startsCi(t, "func ")) continue;
        const name = funcName(t);
        var helper = isHelperName(name);
        var j = i + 1;
        while (!helper and j < lines.len) : (j += 1) {
            const u = trimWs(lines[j]);
            if (startsCi(u, "func ") or startsCi(u, "class ")) break;
            if (u.len > 0 and u[0] != '#' and printsVerdict(u)) helper = true;
        }
        if (helper) try helpers.append(a, name);
    }

    // pass 2: stops and claims
    var stops: std.ArrayList(Stop) = .empty;
    var cur: ?usize = null;
    var muted = false;
    var asserts: i64 = 0;
    var narrated = false;
    var promises: std.ArrayList(V.RClaim) = .empty;
    var last_code: []const u8 = "";
    for (lines, 0..) |raw, k| {
        const n: i64 = @intCast(k + 1);
        const t = trimWs(raw);
        if (t.len == 0) continue;
        // a promise on its own line: what the code above it must print
        if (std.mem.startsWith(u8, t, "#-->")) {
            if (!muted) {
                asserts += 1;
                try promises.append(a, .{ .line = n, .kind = "promise", .claim = last_code, .want = trimWs(t[4..]) });
            }
            continue;
        }
        if (t[0] == '#') continue;
        // a promise beside its code, on one line
        if (std.mem.indexOf(u8, t, "#-->")) |at| {
            const code = printedPart(trimWs(t[0..at]));
            if (!muted) {
                asserts += 1;
                try promises.append(a, .{ .line = n, .kind = "promise", .claim = code, .want = trimWs(t[at + 4 ..]) });
            }
            last_code = code;
            continue;
        }
        last_code = printedPart(t);
        if (startsCi(t, "func ")) {
            const name = funcName(t);
            muted = false;
            for (helpers.items) |h| if (std.ascii.eqlIgnoreCase(h, name)) {
                muted = true;
            };
            continue;
        }
        if (startsCi(t, "class ")) {
            muted = true;
            continue;
        }
        if (muted) continue;
        if (startsCi(t, "scenario(")) {
            narrated = true;
            if (literalArg(t, "scenario(".len)) |title| {
                try stops.append(a, .{ .title = title, .line = n });
                cur = stops.items.len - 1;
            }
            continue;
        }
        if (startsCi(t, "then(")) {
            narrated = true;
            asserts += 1;
            const claim = literalArg(t, "then(".len) orelse continue;
            if (cur == null) {
                try stops.append(a, .{ .title = "(the tour)", .line = 1 });
                cur = stops.items.len - 1;
            }
            try stops.items[cur.?].claims.append(a, .{ .line = n, .kind = "sees", .claim = claim, .want = "" });
            continue;
        }
        // TR6: a claim a person settles (TESTOOR_PROTOCOL_3.md 6.13); its state is the registry's, never the run's
        if (startsCi(t, "thenperceived(")) {
            narrated = true;
            asserts += 1;
            const claim = literalArg(t, "thenperceived(".len) orelse continue;
            if (cur == null) {
                try stops.append(a, .{ .title = "(the tour)", .line = 1 });
                cur = stops.items.len - 1;
            }
            try stops.items[cur.?].claims.append(a, .{ .line = n, .kind = "perceives", .claim = claim, .want = "" });
        }
    }
    // the promises of the file are one stop, as the reference reader made them
    if (promises.items.len > 0) try stops.append(a, .{ .title = "(the file)", .line = 1, .claims = promises });
    var rstops = try a.alloc(V.RStop, stops.items.len);
    for (stops.items, 0..) |s, k| rstops[k] = .{ .title = s.title, .line = s.line, .claims = s.claims.items };
    const dialect = if (narrated) "narrated" else if (promises.items.len > 0) "promises" else "unknown";
    return .{
        .record = .{ .file = file, .dialect = dialect, .asserts = asserts, .stops = rstops, .routes = &.{} },
        .lines = lines.len,
    };
}

/// the expression a line prints, as a promise's claim names it: `? Total(v)` is `Total(v)`
fn printedPart(t: []const u8) []const u8 {
    if (std.mem.startsWith(u8, t, "? ")) return trimWs(t[2..]);
    if (startsCi(t, "print ")) return trimWs(t[6..]);
    return t;
}

/// the record as the Ring face wrote it (`record.json` in the goldens), on one line
pub fn writeRecord(b: *Buf, rd: Read) !void {
    const r = rd.record;
    try b.s("{\"file\":");
    try b.js(r.file);
    try b.s(",\"readable\":1,\"why\":\"\",\"dialect\":");
    try b.js(r.dialect);
    try b.s(",\"lines\":");
    try b.int(@intCast(rd.lines));
    try b.s(",\"asserts\":");
    try b.int(r.asserts);
    try b.s(",\"stops\":[");
    for (r.stops, 0..) |s, k| {
        if (k > 0) try b.c(',');
        try b.s("{\"title\":");
        try b.js(s.title);
        try b.s(",\"line\":");
        try b.int(s.line);
        try b.s(",\"claims\":[");
        for (s.claims, 0..) |c, j| {
            if (j > 0) try b.c(',');
            try b.s("{\"line\":");
            try b.int(c.line);
            try b.s(",\"kind\":");
            try b.js(c.kind);
            try b.s(",\"claim\":");
            try b.js(c.claim);
            try b.s(",\"want\":");
            try b.js(c.want);
            try b.c('}');
        }
        try b.s("]}");
    }
    try b.s("],\"routes\":[]}");
}

/// the Haro face: how its tours end, as data. A refused statement or a runtime error broke the tour; a guard that
/// printed its own `TOTAL:` line FINISHED, whatever its exit code (it exits with its failure count, and those failures
/// are diverged claims, not a break). Verdict lines are not read for endings: a claim's text may hold any of these
pub const face = V.Face{
    .ignore = "THEN  ",
    .verdicts = "THEN ",
    // what base/test/_narrated.haro prints under a failed claim: its values, not the program's errors
    .detail = &.{ "expected: ", "got: " },
    .endings = &.{
        .{ .text = "Haro refused this statement", .ending = "broke" },
        .{ .text = "Error (R", .ending = "broke" },
        .{ .text = "TOTAL: ", .ending = "finished" },
    },
};

// ── tests ────────────────────────────────────────────────────

const testing = std.testing;

test "a literal is one quoted text followed by a comma or a parenthesis; anything built is not" {
    try testing.expectEqualStrings("one is one", literalArg("Then(\"one is one\", n, 1)", 5).?);
    try testing.expectEqualStrings("q", literalArg("Then( 'q' )", 5).?);
    try testing.expect(literalArg("Then(\"a\" + tX, 1, 1)", 5) == null);
    try testing.expect(literalArg("Then(tName, 1, 1)", 5) == null);
    try testing.expect(literalArg("Then(\"never closed, 1, 1)", 5) == null);
}

test "a helper is named so, or prints a verdict; its body holds no claim" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const src = "Scenario(\"s\")\nCheck(1)\nfunc Check(nX)\n\tif nX = 1\n\t\t? \"  [OK] fine\"\n\tend\n\tThen(\"inside a helper\", 1, 1)\nend\n";
    const r = try readHaro(a, "h.haro", src);
    try testing.expectEqual(@as(usize, 1), r.record.stops.len);
    try testing.expectEqual(@as(usize, 0), r.record.stops[0].claims.len);
    try testing.expectEqual(@as(i64, 0), r.record.asserts);
}

test "the names a tour calls: functions and methods, once each, never in a string or a comment" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const src = "load \"inv.haro\"\nScenario(\"gross\")\nThen(\"gross of 100\", Gross(100), 120)\noI = new stzInvoice\n? oI.Total ()  # Rate(1) is a comment\n? \"Label(x) in a string\"\n/* Vat(2)\n   still a comment */ then(\"again\", gross(1), 120)\n";
    const ns = try namesOf(a, src);
    try std.testing.expectEqual(@as(usize, 4), ns.len);
    try std.testing.expectEqualStrings("Scenario", ns[0]);
    try std.testing.expectEqualStrings("Then", ns[1]);
    try std.testing.expectEqualStrings("Gross", ns[2]);
    try std.testing.expectEqualStrings("Total", ns[3]);
}

test "an expected result written in the code is a claim: `#-->` under its code, or beside it" {
    var arena = std.heap.ArenaAllocator.init(std.testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const src = "load \"prices.haro\"\n\n? Total([4, 10, 6])\n#--> 20\n? Total([]) #--> 0\n# a note, not a promise\n";
    const rd = try readHaro(a, "p_narrated.haro", src);
    try std.testing.expectEqualStrings("promises", rd.record.dialect);
    try std.testing.expectEqual(@as(usize, 1), rd.record.stops.len);
    try std.testing.expectEqualStrings("(the file)", rd.record.stops[0].title);
    const cl = rd.record.stops[0].claims;
    try std.testing.expectEqual(@as(usize, 2), cl.len);
    try std.testing.expectEqualStrings("Total([4, 10, 6])", cl[0].claim);
    try std.testing.expectEqualStrings("20", cl[0].want);
    try std.testing.expectEqual(@as(i64, 4), cl[0].line);
    try std.testing.expectEqualStrings("Total([])", cl[1].claim);
    try std.testing.expectEqualStrings("0", cl[1].want);
    try std.testing.expectEqualStrings("promise", cl[1].kind);
}

test "the words of a test in another language: every word, in a string and after // too, as it is spelled" {
    var arena = std.heap.ArenaAllocator.init(testing.allocator);
    defer arena.deinit();
    const a = arena.allocator();
    const py = "from shop import average\nhalf = 7 // total([3, 4])  # Largest\ncheck(\"their receipt\", sorted(carts, key=average))\n";
    const words = try wordsOf(a, py);
    const want = [_][]const u8{ "from", "shop", "import", "average", "half", "total", "Largest", "check", "their", "receipt", "sorted", "carts", "key" };
    try testing.expectEqual(want.len, words.len);
    for (want, 0..) |w, i| try testing.expectEqualStrings(w, words[i]);
    // Haro's rule on the same text loses the name after `//`, which is why it is not used on another language
    for (try namesOf(a, py)) |n| try testing.expect(!std.mem.eql(u8, n, "total"));
    // a name with a letter outside ASCII is one word
    const fr = try wordsOf(a, "check(prix_\xC3\xA9t\xC3\xA9(4) == 4)");
    try testing.expectEqual(@as(usize, 2), fr.len);
    try testing.expectEqualStrings("prix_\xC3\xA9t\xC3\xA9", fr[1]);
}
