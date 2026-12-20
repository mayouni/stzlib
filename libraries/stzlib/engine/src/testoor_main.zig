//! testoor -- the native Testoor runner (roadmap P3.5). No Ring virtual machine: a program that is
//! not Ring (the `stz` command line, a Haro program, a continuous-integration step) calls it as a
//! CHILD, hands it a manifest of tours, and reads the logbook and the exit code.
//!
//!   testoor run MANIFEST.json [--json | --prose] [--seed N] [--repeat N] [--timeout MS] [--start MS] [--ladder]
//!   testoor walk FOLDER [--suffix S] [--haro PATH] [the same options]
//!   testoor graph FILE.haro [--haro PATH] [--out FILE.json]     or     testoor graph --lines LINES.txt [--root DIR] [--out FILE.json]
//!   testoor impact GRAPH.json (--changed ID ... | --diff FILE [--root DIR] [--repo DIR]) [--tours FOLDER [--suffix S]] [--protocol 2]
//!   testoor probe FOLDER [--into COPY] [--suffix S ...] [--haro PATH] [--out FILE.json]
//!   testoor recall LOGBOOK.json --graph GRAPH.json [--out FILE.json]
//!   testoor report LOGBOOK.json --graph GRAPH.json [--impact IMPACT.json ...] [--title T] [--stamp LINE ...] [--out FILE.md]
//!   testoor mutants LOGBOOK.json --graph GRAPH.json [--root DIR] [--top N] [--max-tours K] [--sites S] [--target ID ...] [--into COPY] [--out PLAN.json]
//!   testoor mutate PLAN.json [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]
//!   testoor perceptions REGISTRY.json [--today YYYY-MM-DD] [--out FILE.json]
//!   testoor perceive REGISTRY.json ID --verdict yes|no|unperceived [--by NAME --said WORDS] [--date D] [--sense S] [--artefact PATH] [--act A] [--due D]
//!   testoor inherit FOLDER --subject ENTRY --into COPY [--suffix S] [--library NAME]
//!   testoor inherited LIBRARY_LOGBOOK.json SUBJECT_LOGBOOK.json [--out FILE.json]
//!   testoor explain LOGBOOK.json --graph GRAPH.json [--root DIR] [--repo DIR] [--top N] [--out FILE.json]
//!   testoor incidents STORE.jsonl [--add LOGBOOK.json [--at STAMP]] [--out FILE.json]
//!   testoor map LOGBOOK.json --graph GRAPH.json [--title T] [--out FILE.svg]
//!   testoor invariants GRAPH.json --rules RULES.json [--root DIR] [--class C ...] [--domain CLASS=NAME ...] [--load PATH ...] [--tour FILE.haro] [--out FILE.json]
//!   testoor bind GRAPH.json "SENTENCE" [--top N] [--out FILE.json] | --confirm ID --by NAME --store FILE.jsonl
//!   testoor draft GRAPH.json --node ID [--root DIR] [--load ENTRY] [--domain CLASS=NAME] [--out FILE.haro]
//!   testoor cases FILE.json [--haro PATH] [--twin PATH] [--courts DIR] [--language L] [--timeout MS]
//!   testoor walk ROOT --cases [--haro PATH] [--twin PATH]   (every court_cases.json under ROOT)
//!   testoor varies (FILE.haro [--haro PATH] | --graph GRAPH.json --facts FACTS.json) [--logbook RUN.json] [--out FILE.json]
//!   testoor exhaust TOUR.haro --picks N [--depth K] [--seed S] [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]
//!   testoor property TOUR.haro --domain "NAME KIND ..." [--tries N] [--seed S] [--id ID] [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]
//!   testoor excursions GRAPH.json [--root DIR] [--class C ...] [--domain CLASS=NAME ...] [--load PATH ...] [--tour FILE.haro] [--input NAME] [--show FUNC] [--out FILE.json]
//!   testoor golden DIR     (every judge case under DIR judged again, beside the verdict stored with it)
//!   testoor version
//!
//! `report` writes the evidence report (testoor_report.zig, TESTOOR_PROTOCOL_3.md 6.9): the ladder, what no tour ran, what
//! only a failing tour ran, the tours, what each change reaches, where the evidence is thinnest, and what it does not claim,
//! from a logbook `walk --ladder --graph` wrote, that graph, and the impact records named. `--stamp` lines say what it holds
//! for: the commit, the runtime, the judge.
//!
//! `probe` puts a call in each function and method of the `.haro` files under FOLDER, where they stand, so a walk of the
//! codebase's tours says which each reached (testoor_probe.zig, TESTOOR_PROTOCOL_3.md 6.8); it refuses a folder in a git
//! work tree, since it is meant for a copy. With `--into COPY` it makes that copy first, every file but a `.git`, into a new
//! or empty folder outside FOLDER, and probes the copy, wherever it stands: no file it rewrites was there before. It checks its work with haro graph, and writes the graph record of what it
//! probed to `--out` or the standard output, for `--graph`. `--suffix S`, given once or more, names the files it probes
//! instead (`--suffix .haro --suffix .X`: a library whose files are not all `.haro` yet).
//!
//! `mutants` and `mutate` are mutation (testoor_mutant.zig, TESTOOR_PROTOCOL_3.md 6.11). `mutants` reads a logbook a walk of a
//! probed codebase wrote and its graph record, chooses the functions the tours ran under at most `--max-tours` tours each (3),
//! most callers first, and takes up to `--sites` returns of each (4) until `--top` functions have one (20): the plan. With
//! `--into COPY` it wraps each of those returns in a COPY, every mutant at once, with the mutants' file at its root; it refuses
//! a folder in a git work tree. `mutate` walks the plan's tours in that copy, from the folder the logbook named them from: each
//! once with no mutant on, then each mutant by the steady tours that ran its function, fastest first, until a verdict changes.
//! It writes the mutation record, with a finding in the court's rule shape for each survivor.
//!
//! `recall` reads a logbook that `walk --graph` wrote over a probed codebase, and the graph record it was judged against, and
//! writes the recall record (testoor_recall.zig, TESTOOR_PROTOCOL_3.md 6.10): each tour's functions that ran, how many of them
//! its names reach in the graph -- a change to one of those selects the tour -- and the ones beyond, with the functions the
//! run entered them by. Each tour's file is read where the logbook names it, from the current folder.
//!
//! `--graph GRAPH.json` (run, walk) judges the run against a graph record: a node line names one of its nodes, a node a tour
//! calls by name and never reached is `named`, and the ladder counts the graph's nodes no tour reached.
//!
//! `impact` writes the impact record (TESTOOR_PROTOCOL_3.md 5.1, protocol 3 unless `--protocol 2`) of a change to the
//! nodes named, over a graph record `graph` wrote: the reach, the open nodes that widen it and the nodes they cap, and
//! which tours under FOLDER a change obliges you to walk again -- a tour is selected when its source calls a name of the
//! reach (the Haro face's names, testoor_reader.zig), and every tour is when the graph is not complete. One line of
//! figures goes to the standard error, the reach the compiler bound apart from the reach the open nodes widen.
//!
//! `--diff FILE` (or `-`, the standard input) reads the change from a unified diff instead, `git diff` as it prints one
//! (testoor_diff.zig): each changed line names the node it stands in, a tour whose own file changed is selected, and a line
//! no node holds leaves the record not complete. Each changed file is read from the diff's tree, so a changed line that
//! holds no code (a comment, a blank) changes nothing. The graph is the code after the change. `--root` is the folder haro graph
//! ran in, where the graph's paths start (default: the current folder); `--repo` the folder the diff's paths start from
//! (default: the nearest folder at or above the root that holds `.git`, else the root).
//!
//! `graph` writes the graph record of a Haro unit (testoor_harograph.zig): it runs `haro graph FILE` from the file's folder
//! and reads its lines, or reads lines `haro graph` wrote earlier (`--root` names the folder it ran in, where the unit's files are
//! read for calls by a name built at run time; without it they are not read, and the record says so). The record goes to `--out` or the standard output, and one
//! line of figures to the standard error. Exit 0, or 2 when haro.exe cannot be run or the file cannot be read.
//!
//! `--timeout` is the tour's deadline, counted from its first output; `--start` is the deadline for that first output,
//! counted from the tour's start (0, the default of `run`, is the tour's deadline). `walk` defaults to 20 minutes to
//! start and 10 to run: the start of a .haro tour is haro.exe compiling its image of the library.
//!
//! `walk` finds the `.haro` tours under FOLDER itself (names ending with `_narrated.haro` unless `--suffix` says
//! otherwise; a name beginning with `_` or `.` is never walked), reads each with the Haro face and launches it on
//! haro.exe: `--haro`, else the HARO_EXE variable, else `haro` on the path. No manifest and no other language.
//!
//! `--ladder` writes the evidence ladder (TESTOOR_PROTOCOL_3.md section 2): each node's highest grade.
//!
//! MANIFEST is a file, or `-` for standard input; its shape is in testoor_runner.zig. The logbook is
//! JSON when standard output is a pipe and prose when it is a terminal, unless `--json` or `--prose`
//! says which -- the convention of the Ring runner. Prose streams: each tour's line is written as the
//! tour is judged, and the summary last.
//!
//! The exit code is the RUNNER'S, as the Ring runner's is: 0 when every stop is kept or unperceived,
//! 1 when a stop diverged, a tour did not start, broke, hung, could not be read or is flaky, and 2
//! when the runner itself refused (no manifest, a manifest that is not JSON, a refusal it carries).

const std = @import("std");
const builtin = @import("builtin");
const T = @import("testoor_text.zig");
const J = @import("testoor_json.zig");
const L = @import("testoor_logbook.zig");
const V = @import("testoor_verdict.zig");
const R = @import("testoor_runner.zig");
const W = @import("testoor_walk.zig");
const Hg = @import("testoor_harograph.zig");
const A = @import("testoor_api.zig");
const Rd = @import("testoor_reader.zig");
const G = @import("testoor_graph.zig");
const P = @import("testoor_probe.zig");
const Rp = @import("testoor_report.zig");
const D = @import("testoor_diff.zig");
const M = @import("testoor_mutant.zig");
const X = @import("testoor_excursion.zig");
const Pc = @import("testoor_perception.zig");
const In = @import("testoor_inherit.zig");
const Xp = @import("testoor_explain.zig");
const Pp = @import("testoor_propose.zig");
const Ex = @import("testoor_exhaust.zig");
const Cs = @import("testoor_cases.zig");
const Va = @import("testoor_varies.zig");
const Ck = @import("testoor_clock.zig");
const Pr = @import("testoor_property.zig");
const Gd = @import("testoor_golden.zig");
const Ev = @import("testoor_evidence.zig");
const Gt = @import("testoor_gate.zig");

const version_line = "testoor 3.5 (protocol 2; the Zig core)";

const Mode = enum { auto, json, prose };

var g_a: std.mem.Allocator = undefined;
var g_out: std.fs.File = undefined;

fn eq(x: []const u8, y: []const u8) bool {
    return std.mem.eql(u8, x, y);
}

fn say(s: []const u8) void {
    g_out.writeAll(s) catch {};
}

fn usage() noreturn {
    say("usage: testoor run MANIFEST.json [--json | --prose] [--seed N] [--repeat N] [--timeout MS] [--start MS] [--ladder] [--values] [--graph GRAPH.json] [--impact IMPACT.json] [--perceptions REGISTRY.json]\n       testoor walk FOLDER [--suffix S] [--haro PATH] [--json | --prose] [--seed N] [--repeat N] [--timeout MS] [--start MS] [--ladder] [--values] [--graph GRAPH.json] [--perceptions REGISTRY.json]\n       testoor graph FILE.haro [--haro PATH] [--out FILE.json] | --lines LINES.txt [--root DIR] [--out FILE.json]\n       testoor impact GRAPH.json (--changed ID ... | --diff FILE [--root DIR] [--repo DIR]) [--tours FOLDER [--suffix S]] [--protocol 2]\n       testoor probe FOLDER [--into COPY] [--suffix S ...] [--haro PATH] [--out FILE.json]\n       testoor recall LOGBOOK.json --graph GRAPH.json [--out FILE.json]\n       testoor report LOGBOOK.json --graph GRAPH.json [--impact IMPACT.json ...] [--title T] [--stamp LINE ...] [--out FILE.md]\n       testoor mutants LOGBOOK.json --graph GRAPH.json [--root DIR] [--top N] [--max-tours K] [--sites S] [--target ID ...] [--into COPY] [--out PLAN.json]\n       testoor mutate PLAN.json [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]\n       testoor excursions GRAPH.json [--root DIR] [--class C ...] [--domain CLASS=NAME ...] [--load PATH ...] [--tour FILE.haro] [--input NAME] [--show FUNC] [--out FILE.json]\n       testoor perceptions REGISTRY.json [--today YYYY-MM-DD] [--out FILE.json]\n       testoor perceive REGISTRY.json ID --verdict yes|no|unperceived [--by NAME --said WORDS] [--date D] [--sense S] [--artefact PATH] [--act A] [--due D]\n       testoor inherit FOLDER --subject ENTRY --into COPY [--suffix S] [--library NAME]\n       testoor inherited LIBRARY_LOGBOOK.json SUBJECT_LOGBOOK.json [--out FILE.json]\n       testoor explain LOGBOOK.json --graph GRAPH.json [--root DIR] [--repo DIR] [--top N] [--out FILE.json]\n       testoor incidents STORE.jsonl [--add LOGBOOK.json [--at STAMP]] [--out FILE.json]\n       testoor map LOGBOOK.json --graph GRAPH.json [--title T] [--out FILE.svg]\n       testoor invariants GRAPH.json --rules RULES.json [--root DIR] [--class C ...] [--domain CLASS=NAME ...] [--load PATH ...] [--tour FILE.haro] [--out FILE.json]\n       testoor bind GRAPH.json \"SENTENCE\" [--top N] [--out FILE.json] | --confirm ID --by NAME --store FILE.jsonl\n       testoor draft GRAPH.json --node ID [--root DIR] [--load ENTRY] [--domain CLASS=NAME] [--out FILE.haro]\n       testoor exhaust TOUR.haro --picks N [--depth K] [--seed S] [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]\n       testoor property TOUR.haro --domain \"NAME KIND ...\" [--tries N] [--seed S] [--id ID] [--haro PATH] [--timeout MS] [--start MS] [--out FILE.json]\n       testoor golden DIR\n       testoor cases FILE.json [--haro PATH] [--twin PATH] [--courts DIR] [--language L] [--timeout MS]\n       testoor gate COURT.haro SENTENCE REFINEMENT.rfn --tours FOLDER --graph GRAPH.json --points POINTS.json [--policy SENTENCE --policy-court COURT.haro] [--option VALUE ...] [--seed N] [--haro PATH] [--out FILE.json] [--logbook FILE.json] | --again EVIDENCE.json\n       testoor varies (FILE.haro [--haro PATH] | --graph GRAPH.json --facts FACTS.json) [--logbook RUN.json] [--out FILE.json]\n       testoor version\n");
    std.process.exit(2);
}

/// a tour's line, as soon as the tour is judged
fn streamTour(t: V.Tour) void {
    var b = T.Buf.init(g_a);
    L.tourProse(&b, t) catch return;
    b.c('\n') catch return;
    say(b.done() catch return);
}

fn emit(a: std.mem.Allocator, as_json: bool, streamed: bool, st: L.Settings, tours: []const V.Tour) !void {
    var b = T.Buf.init(a);
    if (as_json) {
        try L.runJson(&b, st, tours);
    } else if (streamed) {
        try L.summary(&b, st, tours);
    } else {
        try L.runProse(&b, st, tours);
    }
    try b.c('\n');
    say(try b.done());
}

fn refuse(a: std.mem.Allocator, mode: Mode, why: []const u8) noreturn {
    const as_json = switch (mode) {
        .json => true,
        .prose => false,
        .auto => !g_out.isTty(),
    };
    const st = L.Settings{ .by = "testoor", .refusal = why };
    emit(a, as_json, false, st, &.{}) catch {};
    std.process.exit(2);
}

fn fail(why: []const u8) noreturn {
    std.fs.File.stderr().writeAll(why) catch {};
    std.process.exit(2);
}

/// `testoor report`: the evidence report, one page a person reads, from a walk's logbook, its graph and impact records
fn report(a: std.mem.Allocator, args: []const []const u8) !void {
    const logbook_file = args[2];
    var graph_file: []const u8 = "";
    var out: []const u8 = "";
    var title: []const u8 = "";
    var impacts: std.ArrayList(J.Value) = .empty;
    var stamp: std.ArrayList([]const u8) = .empty;
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--graph")) {
            graph_file = v;
        } else if (eq(args[i], "--out")) {
            out = v;
        } else if (eq(args[i], "--title")) {
            title = v;
        } else if (eq(args[i], "--stamp")) {
            try stamp.append(a, v);
        } else if (eq(args[i], "--impact")) {
            const t = readText(a, v, 1 << 30) catch |e|
                fail(try std.fmt.allocPrint(a, "testoor report: cannot read {s}: {s}" ++ "\n", .{ v, @errorName(e) }));
            try impacts.append(a, J.parse(a, t) catch fail(try std.fmt.allocPrint(a, "testoor report: {s} is not JSON" ++ "\n", .{v})));
        } else usage();
        i += 1;
    }
    if (graph_file.len == 0) usage();
    const lt = readText(a, logbook_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor report: cannot read {s}: {s}" ++ "\n", .{ logbook_file, @errorName(e) }));
    const lb = J.parse(a, lt) catch fail(try std.fmt.allocPrint(a, "testoor report: {s} is not JSON" ++ "\n", .{logbook_file}));
    const gt = readText(a, graph_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor report: cannot read {s}: {s}" ++ "\n", .{ graph_file, @errorName(e) }));
    const g = G.fromValue(a, J.parse(a, gt) catch fail("testoor report: the graph is not JSON" ++ "\n")) catch
        fail("testoor report: the graph is not a graph record" ++ "\n");
    const page = Rp.markdown(a, lb, g, impacts.items, .{ .title = title, .stamp = stamp.items }) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor report: {s} has no ladder -- walk with --ladder and --graph ({s})" ++ "\n", .{ logbook_file, @errorName(e) }));
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = page }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor report: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(page);
    }
}

/// haro graph's first block for one file, run from the file's folder
fn graphBlock(a: std.mem.Allocator, haro: []const u8, path: []const u8) !P.Block {
    const argv = [_][]const u8{ haro, "graph", std.fs.path.basename(path) };
    const r = std.process.Child.run(.{
        .allocator = a,
        .argv = &argv,
        .cwd = std.fs.path.dirname(path) orelse ".",
        .max_output_bytes = 1 << 30,
    }) catch |e| fail(try std.fmt.allocPrint(a, "testoor probe: cannot run {s}: {s}" ++ "\n", .{ haro, @errorName(e) }));
    if (std.mem.indexOf(u8, r.stdout, "FILE|") == null) {
        fail(try std.fmt.allocPrint(a, "testoor probe: haro graph printed no unit for {s}" ++ "\n" ++ "{s}", .{ path, r.stderr }));
    }
    return P.firstBlock(a, r.stdout);
}

/// `testoor probe`: a call in each function and method of a COPY of a Haro codebase, so a walk says which a tour reached
/// (testoor_probe.zig), and the graph record of what it probed, for `run` and `walk` to judge against (`--graph`)
fn probe(a: std.mem.Allocator, args: []const []const u8) !void {
    var haro: []const u8 = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro";
    var folder: []const u8 = "";
    var out: []const u8 = "";
    var into: []const u8 = "";
    var suffixes: std.ArrayList([]const u8) = .empty;
    var i: usize = 2;
    while (i < args.len) : (i += 1) {
        if (eq(args[i], "--haro") and i + 1 < args.len) {
            haro = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--out") and i + 1 < args.len) {
            out = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--into") and i + 1 < args.len) {
            into = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--suffix") and i + 1 < args.len) {
            try suffixes.append(a, args[i + 1]);
            i += 1;
        } else if (folder.len == 0 and !std.mem.startsWith(u8, args[i], "--")) {
            folder = args[i];
        } else {
            usage();
        }
    }
    if (folder.len == 0) usage();
    // a copy, never a repository: the files are rewritten where they stand
    const real = std.fs.cwd().realpathAlloc(a, folder) catch fail(try std.fmt.allocPrint(a, "testoor probe: no such folder: {s}" ++ "\n", .{folder}));
    if (into.len > 0) {
        // --into: Testoor makes the copy, so no file it rewrites was there before it; the copy may stand in a work tree
        const spf = try std.fs.path.join(a, &.{ folder, P.probe_file });
        if (std.fs.cwd().access(spf, .{})) |_| {
            fail(try std.fmt.allocPrint(a, "testoor probe: {s} is probed already ({s}); probe a fresh copy" ++ "\n", .{ folder, spf }));
        } else |_| {}
        const copied = P.copyInto(a, std.fs.cwd(), folder, into) catch |e| switch (e) {
            error.CopyInsideFolder => fail(try std.fmt.allocPrint(a, "testoor probe: {s} lies inside {s}; copy it into a folder outside it" ++ "\n", .{ into, folder })),
            error.CopyNotEmpty => fail(try std.fmt.allocPrint(a, "testoor probe: {s} is not empty; copy into a fresh folder" ++ "\n", .{into})),
            else => fail(try std.fmt.allocPrint(a, "testoor probe: cannot copy {s} into {s}: {s}" ++ "\n", .{ folder, into, @errorName(e) })),
        };
        sayErr(try std.fmt.allocPrint(a, "testoor probe: {s} copied into {s}, {d} file(s)" ++ "\n", .{ folder, into, copied }));
        folder = into;
    } else {
        var up: ?[]const u8 = real;
        while (up) |d| : (up = std.fs.path.dirname(d)) {
            const g = try std.fs.path.join(a, &.{ d, ".git" });
            if (std.fs.cwd().access(g, .{})) |_| {
                fail(try std.fmt.allocPrint(a, "testoor probe: {s} is in a git work tree ({s}); probe a copy, or name one with --into COPY -- the files are rewritten where they stand" ++ "\n", .{ folder, d }));
            } else |_| {}
        }
    }
    const pf = try std.fs.path.join(a, &.{ folder, P.probe_file });
    if (std.fs.cwd().access(pf, .{})) |_| {
        fail(try std.fmt.allocPrint(a, "testoor probe: {s} is probed already ({s}); probe a fresh copy" ++ "\n", .{ folder, pf }));
    } else |_| {}
    // the files it probes: those ending in a suffix given, `.haro` when none is, each once, in one sorted order
    if (suffixes.items.len == 0) try suffixes.append(a, ".haro");
    var found: std.ArrayList([]const u8) = .empty;
    for (suffixes.items) |sfx| {
        const part = R.discover(a, folder, sfx) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor probe: cannot read {s}: {s}" ++ "\n", .{ folder, @errorName(e) }));
        for (part) |rel| {
            var have = false;
            for (found.items) |x| {
                if (eq(x, rel)) have = true;
            }
            if (!have) try found.append(a, rel);
        }
    }
    std.mem.sort([]const u8, found.items, {}, struct {
        fn lt(_: void, x: []const u8, y: []const u8) bool {
            return std.mem.lessThan(u8, x, y);
        }
    }.lt);
    const files = found.items;
    if (files.len == 0) fail(try std.fmt.allocPrint(a, "testoor probe: no file ending in {s} under {s}" ++ "\n", .{ try std.mem.join(a, " or ", suffixes.items), folder }));

    // the unit: every file of the folder loaded by one, read by haro graph once before any file changes, so a call from one
    // file into another is an edge of the record (testoor_probe.zig, ownRecord)
    var unit = T.Buf.init(a);
    try unit.s("# written by testoor probe for one reading of haro graph, and removed after it" ++ "\n");
    for (files) |rel| {
        try unit.s("load ");
        try unit.js(rel);
        try unit.s("\n");
    }
    const unit_path = try std.fs.path.join(a, &.{ folder, "_testoor_unit.haro" });
    std.fs.cwd().writeFile(.{ .sub_path = unit_path, .data = unit.list.items }) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor probe: cannot write {s}: {s}" ++ "\n", .{ unit_path, @errorName(e) }));
    const unit_argv = [_][]const u8{ haro, "graph", "_testoor_unit.haro" };
    const unit_run = std.process.Child.run(.{
        .allocator = a,
        .argv = &unit_argv,
        .cwd = folder,
        .max_output_bytes = 1 << 30,
    }) catch |e| fail(try std.fmt.allocPrint(a, "testoor probe: cannot run {s}: {s}" ++ "\n", .{ haro, @errorName(e) }));
    if (std.mem.indexOf(u8, unit_run.stdout, "FILE|") == null) {
        std.fs.cwd().deleteFile(unit_path) catch {};
        fail(try std.fmt.allocPrint(a, "testoor probe: haro graph printed no unit for the folder" ++ "\n" ++ "{s}", .{unit_run.stderr}));
    }
    // read now, while the files are as the codebase has them: the face reads them for calls by a name built at run time
    const subject = try Hg.normPath(a, folder);
    const unit_record = try Hg.fromLinesWith(a, unit_run.stdout, folder, .{ .subject = subject });
    std.fs.cwd().deleteFile(unit_path) catch {};

    var ids: std.ArrayList([]const u8) = .empty;
    var own: std.ArrayList(P.Own) = .empty;
    var notes = T.Buf.init(a);
    var n_skipped: usize = 0;
    var crlf = false;
    const Done = struct { path: []const u8, rel: []const u8, before: P.Block, ids: []const []const u8 };
    var done: std.ArrayList(Done) = .empty;
    for (files) |rel| {
        const path = try std.fs.path.join(a, &.{ folder, rel });
        const blk = try graphBlock(a, haro, path);
        for (blk.defs) |d| try own.append(a, .{ .def = d, .file = rel });
        if (blk.defs.len == 0) continue;
        const src = readText(a, path, 256 * 1024 * 1024) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor probe: cannot read {s}: {s}" ++ "\n", .{ path, @errorName(e) }));
        if (std.mem.indexOf(u8, src, "\r\n") != null) crlf = true;
        const r = try P.instrument(a, src, blk.defs, blk.starts, ids.items.len + 1, try P.relPath(a, std.fs.path.dirname(rel) orelse "", P.probe_file), P.placeFor(rel));
        for (r.skipped) |s| {
            if (n_skipped < 5) try notes.s(try std.fmt.allocPrint(a, "; {s} ({s}, line {d}) {s}", .{ s.id, rel, s.line, s.why }));
            n_skipped += 1;
        }
        if (r.ids.len == 0) continue;
        std.fs.cwd().writeFile(.{ .sub_path = path, .data = r.text }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor probe: cannot write {s}: {s}" ++ "\n", .{ path, @errorName(e) }));
        try ids.appendSlice(a, r.ids);
        try done.append(a, .{ .path = path, .rel = rel, .before = blk, .ids = r.ids });
    }
    std.fs.cwd().writeFile(.{ .sub_path = pf, .data = try P.probeSource(a, ids.items, crlf) }) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor probe: cannot write {s}: {s}" ++ "\n", .{ pf, @errorName(e) }));

    // the check: haro graph names the same definitions on the same lines in each probed file, finishes what it finished,
    // and each probed definition calls the probe
    var wrong = T.Buf.init(a);
    for (done.items) |d| {
        const after = try graphBlock(a, haro, d.path);
        var same = after.defs.len == d.before.defs.len and after.unfinished.len == d.before.unfinished.len;
        if (same) for (after.defs, d.before.defs) |x, y| {
            if (!std.ascii.eqlIgnoreCase(x.id, y.id) or x.line != y.line) same = false;
        };
        if (!same) {
            try wrong.s(try std.fmt.allocPrint(a, "  {s}: haro graph reads other definitions, or finishes fewer, once it is probed" ++ "\n", .{d.rel}));
            continue;
        }
        for (d.ids) |id| {
            var calls = false;
            for (after.lines) |l| {
                var it = std.mem.splitScalar(u8, l, '|');
                const tag = it.next() orelse "";
                const from = it.next() orelse "";
                const to = it.next() orelse "";
                if (eq(tag, "CALL") and std.ascii.eqlIgnoreCase(from, id) and std.ascii.eqlIgnoreCase(to, P.hit_name)) calls = true;
            }
            if (!calls) try wrong.s(try std.fmt.allocPrint(a, "  {s}: {s} does not call the probe once it is probed" ++ "\n", .{ d.rel, id }));
        }
    }
    if (wrong.list.items.len > 0) fail(try std.fmt.allocPrint(a, "testoor probe: the check failed, and the copy under {s} is probed as it stands:" ++ "\n" ++ "{s}", .{ folder, wrong.list.items }));

    const record = try P.ownRecord(a, unit_record, own.items, files, subject);
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = record }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor probe: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(record);
    }
    const doc = try J.parse(a, record);
    const nn = (doc.get("nodes") orelse unreachable).items().len;
    const why = (doc.get("why") orelse unreachable).str_();
    var line = try std.fmt.allocPrint(a, "testoor probe: {d} file(s), {d} function(s) and method(s) probed", .{ files.len, ids.items.len });
    if (n_skipped > 0) line = try std.fmt.allocPrint(a, "{s}, {d} not{s}{s}", .{ line, n_skipped, notes.list.items, if (n_skipped > 5) "; ..." else "" });
    line = try std.fmt.allocPrint(a, "{s}; the record holds {d} node(s), {s}{s}", .{ line, nn, if (why.len == 0) "complete" else "not complete: ", why });
    std.fs.File.stderr().writeAll(try std.fmt.allocPrint(a, "{s}" ++ "\n", .{line})) catch {};
}

/// `testoor graph`: a Haro unit's graph record, from haro.exe or from lines it printed earlier
fn graph(a: std.mem.Allocator, args: []const []const u8) !void {
    var haro: []const u8 = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro";
    var file: []const u8 = "";
    var lines_file: []const u8 = "";
    var root: ?[]const u8 = null;
    var out: []const u8 = "";
    var i: usize = 2;
    while (i < args.len) : (i += 1) {
        if (eq(args[i], "--haro") and i + 1 < args.len) {
            haro = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--out") and i + 1 < args.len) {
            out = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--lines") and i + 1 < args.len) {
            lines_file = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--root") and i + 1 < args.len) {
            root = args[i + 1];
            i += 1;
        } else if (file.len == 0 and !std.mem.startsWith(u8, args[i], "--")) {
            file = args[i];
        } else {
            usage();
        }
    }
    var text: []const u8 = undefined;
    if (lines_file.len > 0) {
        text = readText(a, lines_file, 1 << 30) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor graph: cannot read {s}: {s}" ++ "\n", .{ lines_file, @errorName(e) }));
        if (std.mem.indexOf(u8, text, "FILE|") == null)
            fail(try std.fmt.allocPrint(a, "testoor graph: {s} holds no line that begins FILE|: it is not the lines of a graph" ++ "\n", .{lines_file}));
    } else {
        if (file.len == 0) usage();
        std.fs.cwd().access(file, .{}) catch fail(try std.fmt.allocPrint(a, "testoor graph: no such file: {s}" ++ "\n", .{file}));
        const argv = [_][]const u8{ haro, "graph", std.fs.path.basename(file) };
        const r = std.process.Child.run(.{
            .allocator = a,
            .argv = &argv,
            .cwd = std.fs.path.dirname(file) orelse ".",
            .max_output_bytes = 1 << 30,
        }) catch |e| fail(try std.fmt.allocPrint(a, "testoor graph: cannot run {s}: {s}" ++ "\n", .{ haro, @errorName(e) }));
        text = r.stdout;
        root = std.fs.path.dirname(file) orelse ".";
        if (std.mem.indexOf(u8, text, "FILE|") == null) {
            fail(try std.fmt.allocPrint(a, "testoor graph: haro graph printed no unit for {s}" ++ "\n" ++ "{s}", .{ file, r.stderr }));
        }
    }
    const record = try Hg.fromLines(a, text, root);
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = record }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor graph: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(record);
    }
    const doc = try J.parse(a, record);
    const nn = (doc.get("nodes") orelse unreachable).items().len;
    const ne = (doc.get("edges") orelse unreachable).items().len;
    const why = (doc.get("why") orelse unreachable).str_();
    const language = if (doc.get("language")) |l| l.str_() else "haro";
    // a unit in another language is complete because its tool says that it looked: the line says whose statement it is
    const whose = if (why.len == 0 and !eq(language, "haro"))
        try std.fmt.allocPrint(a, ": the tool that wrote the lines says that it looked for calls by a name built at run time ({s})", .{language})
    else
        "";
    std.fs.File.stderr().writeAll(try std.fmt.allocPrint(a, "testoor graph: {d} nodes, {d} edges, {s}{s}{s}" ++ "\n", .{
        nn, ne, if (why.len == 0) "complete" else "not complete: ", why, whose,
    })) catch {};
}

/// A file's text. A file that `>` wrote in Windows PowerShell 5.1 is UTF-16 with a mark at its start: it is read as the
/// text it holds, so that a record sent into a file by a shell is the record (TESTOOR_PROTOCOL_3.md section 6.23)
fn readText(a: std.mem.Allocator, path: []const u8, max: usize) ![]const u8 {
    return T.asUtf8(a, try std.fs.cwd().readFileAlloc(a, path, max));
}

/// the language a graph record names, Haro's when it names none
fn languageOf(a: std.mem.Allocator, graph_text: []const u8) []const u8 {
    const doc = J.parse(a, graph_text) catch return "haro";
    const l = if (doc.get("language")) |x| x.str_() else "";
    return if (l.len == 0) "haro" else l;
}

/// the names of a test's text, by the rule of the unit's language: Haro's reading for a Haro unit, every word for another
fn tourNames(a: std.mem.Allocator, haro_unit: bool, src: []const u8) ![]const []const u8 {
    return if (haro_unit) Rd.namesOf(a, src) else Rd.wordsOf(a, src);
}

/// a path with forward slashes, as the core compares paths
fn slashes(a: std.mem.Allocator, p: []const u8) ![]const u8 {
    const out = try a.dupe(u8, p);
    for (out) |*ch| {
        if (ch.* == '\\') ch.* = '/';
    }
    return out;
}

/// the nearest folder at or above `start` that holds `.git` (a folder, or a file in a linked work tree); else `start`
fn gitTop(a: std.mem.Allocator, start: []const u8) ![]const u8 {
    var dir: []const u8 = start;
    while (true) {
        const dot_git = try std.fs.path.join(a, &.{ dir, ".git" });
        if (std.fs.cwd().access(dot_git, .{})) {
            return dir;
        } else |_| {
            dir = std.fs.path.dirname(dir) orelse return start;
        }
    }
}

/// `testoor impact`: the impact record of a change, over a Haro unit's graph record, with the tours it selects
fn impact(a: std.mem.Allocator, args: []const []const u8) !void {
    const graph_file = args[2];
    var changed: std.ArrayList([]const u8) = .empty;
    var tours_dir: []const u8 = "";
    var suffix: []const u8 = "_narrated.haro";
    var protocol: []const u8 = "3";
    var diff_file: ?[]const u8 = null;
    var root_dir: []const u8 = ".";
    var repo_dir: ?[]const u8 = null;
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (eq(args[i], "--changed") and i + 1 < args.len) {
            try changed.append(a, args[i + 1]);
            i += 1;
        } else if (eq(args[i], "--diff") and i + 1 < args.len) {
            diff_file = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--root") and i + 1 < args.len) {
            root_dir = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--repo") and i + 1 < args.len) {
            repo_dir = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--tours") and i + 1 < args.len) {
            tours_dir = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--suffix") and i + 1 < args.len) {
            suffix = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--protocol") and i + 1 < args.len) {
            protocol = args[i + 1];
            i += 1;
        } else usage();
    }
    if (changed.items.len == 0 and diff_file == null) usage();
    const graph_text = readText(a, graph_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor impact: cannot read {s}: {s}" ++ "\n", .{ graph_file, @errorName(e) }));
    const haro_unit = eq(languageOf(a, graph_text), "haro");
    var b = T.Buf.init(a);
    try b.s("{\"protocol\":");
    try b.s(if (eq(protocol, "2")) "2" else "3");
    try b.s(",\"graph\":");
    try b.s(graph_text);
    try b.s(",\"changed\":[");
    for (changed.items, 0..) |c, k| {
        if (k > 0) try b.c(',');
        try b.js(c);
    }
    try b.c(']');
    // the change read from a diff: its text, and the two folders its paths and the graph's start from, absolute
    if (diff_file) |df| {
        const text = (if (eq(df, "-"))
            std.fs.File.stdin().readToEndAlloc(a, 1 << 30)
        else
            readText(a, df, 1 << 30)) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor impact: cannot read the diff {s}: {s}" ++ "\n", .{ df, @errorName(e) }));
        const root_abs = try slashes(a, try std.fs.path.resolve(a, &.{root_dir}));
        const repo_abs = if (repo_dir) |r| try slashes(a, try std.fs.path.resolve(a, &.{r})) else try gitTop(a, root_abs);
        try b.s(",\"diff\":");
        try b.js(text);
        try b.s(",\"root\":");
        try b.js(root_abs);
        try b.s(",\"repo\":");
        try b.js(repo_abs);
        // each changed file's text after the change, read from the diff's tree: which of its changed lines hold code. A file
        // that cannot be read is left out, and its lines are all taken as code
        try b.s(",\"texts\":[");
        var n_texts: usize = 0;
        for (try D.parse(a, text)) |fc| {
            if (fc.new.len == 0) continue;
            // which lines hold code is read with Haro's rule for strings and comments: a file of another language is given
            // no text, so each of its changed lines is taken as code
            if (!haro_unit) continue;
            const src = readText(a, try std.fs.path.join(a, &.{ repo_abs, fc.new }), 64 * 1024 * 1024) catch continue;
            if (n_texts > 0) try b.c(',');
            n_texts += 1;
            try b.s("{\"path\":");
            try b.js(fc.new);
            try b.s(",\"text\":");
            try b.js(src);
            try b.c('}');
        }
        try b.c(']');
    }
    try b.s(",\"tours\":[");
    var n_tours: usize = 0;
    if (tours_dir.len > 0) {
        const found = R.discover(a, tours_dir, suffix) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor impact: no such folder: {s} ({s})" ++ "\n", .{ tours_dir, @errorName(e) }));
        for (found) |rel| {
            const path = try std.fs.path.join(a, &.{ tours_dir, rel });
            const src = readText(a, path, 64 * 1024 * 1024) catch continue;
            if (n_tours > 0) try b.c(',');
            n_tours += 1;
            try b.s("{\"file\":");
            try b.js(rel);
            if (diff_file != null) {
                try b.s(",\"at\":");
                try b.js(try slashes(a, try std.fs.path.resolve(a, &.{path})));
            }
            try b.s(",\"names\":[");
            for (try tourNames(a, haro_unit, src), 0..) |nm, k| {
                if (k > 0) try b.c(',');
                try b.js(nm);
            }
            try b.s("]}");
        }
    }
    try b.s("]}");
    const record = A.impactJson(a, try b.done()) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor impact: {s} is not a graph record ({s})" ++ "\n", .{ graph_file, @errorName(e) }));
    say(record);
    say("\n");
    // the figures: the reach the compiler bound, then what the open nodes widen it to
    const doc = try J.parse(a, record);
    const sel = (doc.get("selected") orelse unreachable).items().len;
    var line = try std.fmt.allocPrint(a, "testoor impact: selected {d} of {d} tours", .{ sel, n_tours });
    if (doc.get("reach")) |rv| {
        const reach = rv.items();
        const widened = (doc.get("widened") orelse unreachable).items();
        var bound = reach.len;
        if (widened.len > 0) {
            for (reach, 0..) |r, k| {
                if (std.mem.eql(u8, r.str_(), widened[0].str_())) {
                    bound = k;
                    break;
                }
            }
        }
        line = try std.fmt.allocPrint(a, "{s}; the change reaches {d} node(s) by calls the compiler bound, and {d} once {d} open node(s) and their callers widen it; {d} capped", .{
            line, bound, reach.len, widened.len, (doc.get("capped") orelse unreachable).items().len,
        });
    }
    if (doc.get("diff")) |dv| {
        line = try std.fmt.allocPrint(a, "{s}; the diff: {d} file(s), {d} hunk(s), {d} line(s) of which {d} hold no code, {d} node(s) changed, {d} tour(s) changed, {d} file(s) outside the unit, {d} definition(s) removed", .{
            line,
            (dv.get("files") orelse unreachable).int_(),
            (dv.get("hunks") orelse unreachable).int_(),
            (dv.get("lines") orelse unreachable).int_(),
            (dv.get("quiet") orelse unreachable).int_(),
            (doc.get("changed") orelse unreachable).items().len,
            (dv.get("touched") orelse unreachable).items().len,
            (dv.get("outside") orelse unreachable).items().len,
            (dv.get("removed") orelse unreachable).items().len,
        });
    }
    const why = (doc.get("why") orelse unreachable).str_();
    if (why.len > 0) line = try std.fmt.allocPrint(a, "{s}; the record is not complete, so every tour is selected: {s}", .{ line, why });
    std.fs.File.stderr().writeAll(try std.fmt.allocPrint(a, "{s}" ++ "\n", .{line})) catch {};
}

/// `testoor recall`: what each tour of a walk ran beyond what its names reach in the graph it was judged against
/// (TESTOOR_PROTOCOL_3.md 6.10). The ids a tour ran are its `observed` nodes; its names are read from its file, where the
/// logbook names it, from the current folder. A file that cannot be read gives the tour no names, and the line says so.
fn recallCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const log_file = args[2];
    var graph_file: []const u8 = "";
    var out: []const u8 = "";
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (eq(args[i], "--graph") and i + 1 < args.len) {
            graph_file = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--out") and i + 1 < args.len) {
            out = args[i + 1];
            i += 1;
        } else usage();
    }
    if (graph_file.len == 0) usage();
    const log_text = readText(a, log_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor recall: cannot read {s}: {s}" ++ "\n", .{ log_file, @errorName(e) }));
    const graph_text = readText(a, graph_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor recall: cannot read {s}: {s}" ++ "\n", .{ graph_file, @errorName(e) }));
    const log = J.parse(a, log_text) catch fail(try std.fmt.allocPrint(a, "testoor recall: {s} is not JSON" ++ "\n", .{log_file}));
    const haro_unit = eq(languageOf(a, graph_text), "haro");
    var b = T.Buf.init(a);
    try b.s("{\"graph\":");
    try b.s(graph_text);
    try b.s(",\"tours\":[");
    var unread: usize = 0;
    var first_unread: []const u8 = "";
    const no_tours: []const J.Value = &.{};
    const tours = if (log.get("tours")) |tv| tv.items() else no_tours;
    for (tours, 0..) |t, k| {
        const file = if (t.get("file")) |x| x.str_() else "";
        if (k > 0) try b.c(',');
        try b.s("{\"file\":");
        try b.js(file);
        try b.s(",\"names\":[");
        if (readText(a, file, 64 * 1024 * 1024)) |src| {
            for (try tourNames(a, haro_unit, src), 0..) |nm, j| {
                if (j > 0) try b.c(',');
                try b.js(nm);
            }
        } else |_| {
            if (unread == 0) first_unread = file;
            unread += 1;
        }
        try b.s("],\"ran\":[");
        var n_ran: usize = 0;
        if (t.get("nodes")) |nv| for (nv.items()) |n| {
            const ev = if (n.get("evidence")) |x| x.str_() else "";
            if (!eq(ev, "observed")) continue;
            if (n_ran > 0) try b.c(',');
            n_ran += 1;
            try b.js(if (n.get("id")) |x| x.str_() else "");
        };
        try b.s("]}");
    }
    try b.s("]}");
    const record = A.recallJson(a, try b.done()) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor recall: {s} is not a graph record ({s})" ++ "\n", .{ graph_file, @errorName(e) }));
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = record }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor recall: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(record);
        say("\n");
    }
    const doc = try J.parse(a, record);
    const pairs = doc.get("pairs") orelse unreachable;
    const fns = doc.get("functions") orelse unreachable;
    var line = try std.fmt.allocPrint(a, "testoor recall: {d} tour(s) ran {d} function(s) of the graph's {d}, {d} (tour, function) pair(s); the tours' names reach {d} of the pairs and {d} lie beyond them, over {d} function(s) the run entered at {d}", .{
        tours.len,
        (fns.get("ran") orelse unreachable).int_(),
        (fns.get("owned") orelse unreachable).int_(),
        (pairs.get("ran") orelse unreachable).int_(),
        (pairs.get("bound") orelse unreachable).int_(),
        (pairs.get("missed") orelse unreachable).int_(),
        (fns.get("missed") orelse unreachable).int_(),
        (doc.get("entries") orelse unreachable).items().len,
    });
    const unowned = (doc.get("unowned") orelse unreachable).int_();
    if (unowned > 0) line = try std.fmt.allocPrint(a, "{s}; {d} id(s) the logbook names are not the graph's, and are left out", .{ line, unowned });
    if (unread > 0) line = try std.fmt.allocPrint(a, "{s}; {d} tour file(s) could not be read, so those tours name nothing (the first: {s})", .{ line, unread, first_unread });
    const why = (doc.get("why") orelse unreachable).str_();
    line = if (why.len > 0)
        try std.fmt.allocPrint(a, "{s}; the graph is not complete, so impact selects every tour whatever these say: {s}", .{ line, why })
    else
        try std.fmt.allocPrint(a, "{s}; the graph is complete", .{line});
    std.fs.File.stderr().writeAll(try std.fmt.allocPrint(a, "{s}" ++ "\n", .{line})) catch {};
}

fn parseCount(a: std.mem.Allocator, flag: []const u8, s: []const u8) usize {
    return std.fmt.parseInt(usize, s, 10) catch fail(std.fmt.allocPrint(a, "testoor: {s} takes a whole number, not {s}" ++ "\n", .{ flag, s }) catch "testoor: a count is not a whole number\n");
}

/// a folder in a git work tree is refused: the files are rewritten where they stand, so it must be a copy
fn refuseWorkTree(a: std.mem.Allocator, cmd: []const u8, folder: []const u8) !void {
    const real = std.fs.cwd().realpathAlloc(a, folder) catch fail(try std.fmt.allocPrint(a, "testoor {s}: no such folder: {s}" ++ "\n", .{ cmd, folder }));
    var up: ?[]const u8 = real;
    while (up) |d| : (up = std.fs.path.dirname(d)) {
        const g = try std.fs.path.join(a, &.{ d, ".git" });
        if (std.fs.cwd().access(g, .{})) |_| {
            fail(try std.fmt.allocPrint(a, "testoor {s}: {s} is in a git work tree ({s}); use a copy -- the files are rewritten where they stand" ++ "\n", .{ cmd, folder, d }));
        } else |_| {}
    }
}

/// `testoor mutants`: the plan of a mutation (testoor_mutant.zig, TESTOOR_PROTOCOL_3.md 6.11) -- the functions to mutate, from
/// the graph and the walk's logbook, and the returns of each that a call can wrap -- and, with `--into`, those calls written
/// into a COPY with the mutants' file at its root. The sources are read under `--root`, where the graph's paths start.
fn mutantsCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const log_file = args[2];
    var graph_file: []const u8 = "";
    var root: []const u8 = ".";
    var into: []const u8 = "";
    var out: []const u8 = "";
    var rule = M.Rule{};
    var only: std.ArrayList([]const u8) = .empty;
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--graph")) {
            graph_file = args[i + 1];
        } else if (eq(args[i], "--target")) {
            try only.append(a, args[i + 1]);
        } else if (eq(args[i], "--root")) {
            root = args[i + 1];
        } else if (eq(args[i], "--into")) {
            into = args[i + 1];
        } else if (eq(args[i], "--out")) {
            out = args[i + 1];
        } else if (eq(args[i], "--top")) {
            rule.top = parseCount(a, "--top", args[i + 1]);
        } else if (eq(args[i], "--max-tours")) {
            rule.max_tours = parseCount(a, "--max-tours", args[i + 1]);
        } else if (eq(args[i], "--sites")) {
            rule.sites = parseCount(a, "--sites", args[i + 1]);
        } else usage();
        i += 1;
    }
    if (graph_file.len == 0) usage();
    rule.only = only.items;
    const log_text = readText(a, log_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor mutants: cannot read {s}: {s}" ++ "\n", .{ log_file, @errorName(e) }));
    const graph_text = readText(a, graph_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor mutants: cannot read {s}: {s}" ++ "\n", .{ graph_file, @errorName(e) }));
    const log = J.parse(a, log_text) catch fail(try std.fmt.allocPrint(a, "testoor mutants: {s} is not JSON" ++ "\n", .{log_file}));
    const g = G.fromValue(a, J.parse(a, graph_text) catch fail(try std.fmt.allocPrint(a, "testoor mutants: {s} is not JSON" ++ "\n", .{graph_file}))) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor mutants: {s} is not a graph record ({s})" ++ "\n", .{ graph_file, @errorName(e) }));
    const FromRoot = struct {
        fn read(ctx: *const anyopaque, al: std.mem.Allocator, file: []const u8) ?[]const u8 {
            const dir: *const []const u8 = @ptrCast(@alignCast(ctx));
            const path = std.fs.path.join(al, &.{ dir.*, file }) catch return null;
            return std.fs.cwd().readFileAlloc(al, path, 256 * 1024 * 1024) catch null;
        }
    };
    const p = try M.plan(a, g, log, log_file, rule, .{ .ctx = @ptrCast(&root), .read = FromRoot.read });

    // the copy: each file's returns wrapped, the mutants' file at its root
    if (into.len > 0) {
        // A folder that holds the probe's file at its root is a copy `testoor probe --into` made: probe refuses to rewrite
        // a folder of a work tree in place, so every file of such a copy was written by Testoor, and may be rewritten.
        const made = try std.fs.path.join(a, &.{ into, P.probe_file });
        const by_probe = if (std.fs.cwd().access(made, .{})) |_| true else |_| false;
        if (!by_probe) try refuseWorkTree(a, "mutants", into);
        const sf = try std.fs.path.join(a, &.{ into, M.support_file });
        if (std.fs.cwd().access(sf, .{})) |_| {
            fail(try std.fmt.allocPrint(a, "testoor mutants: {s} holds mutants already ({s}); write into a fresh copy" ++ "\n", .{ into, sf }));
        } else |_| {}
        for (try M.copies(a, p)) |c| {
            const path = try std.fs.path.join(a, &.{ into, c.file });
            std.fs.cwd().writeFile(.{ .sub_path = path, .data = c.text }) catch |e|
                fail(try std.fmt.allocPrint(a, "testoor mutants: cannot write {s}: {s}" ++ "\n", .{ path, @errorName(e) }));
        }
        std.fs.cwd().writeFile(.{ .sub_path = sf, .data = try M.supportSource(a, M.planCrlf(p)) }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor mutants: cannot write {s}: {s}" ++ "\n", .{ sf, @errorName(e) }));
    }

    const text = try M.planJson(a, p);
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = text }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor mutants: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(text);
    }
    var line = try std.fmt.allocPrint(a, "testoor mutants: {d} function(s) the tours ran under at most {d} tour(s) each; {d} mutant(s) in {d} function(s), the first {d} looked at and {d} left for a name taken before them -- {d} with no return a call can wrap, {d} return(s) passed", .{ p.candidates, rule.max_tours, p.mutants.len, p.targets.len, p.looked, p.same_name, p.no_return, p.passed.len });
    if (p.unread > 0) line = try std.fmt.allocPrint(a, "{s}; {d} source(s) under {s} could not be read", .{ line, p.unread, root });
    for (p.missing) |m| line = try std.fmt.allocPrint(a, "{s}; {s} was named and no tour ran it", .{ line, m });
    if (into.len > 0) line = try std.fmt.allocPrint(a, "{s}; written into {s}", .{ line, into });
    std.fs.File.stderr().writeAll(try std.fmt.allocPrint(a, "{s}" ++ "\n", .{line})) catch {};
}

/// a long line cut around the column where it parts from another, so a person sees the difference and its neighbours
fn around(a: std.mem.Allocator, line: []const u8, col: usize) ![]const u8 {
    if (line.len <= 100) return line;
    const from = if (col > 40) col - 40 else 0;
    const to = @min(line.len, from + 100);
    return std.fmt.allocPrint(a, "{s}{s}{s}", .{ if (from > 0) "..." else "", line[from..to], if (to < line.len) "..." else "" });
}

/// `testoor golden DIR`: every judge case under DIR, or DIR itself when it is one, judged again by the core and set
/// against the verdict stored with it (testoor_golden.zig, TESTOOR_PROTOCOL_3.md 6.21). One line for each case, `SAME` or
/// `DIFFERS` with the first line where the two verdicts part; exit 1 when a case differs, 2 when DIR holds no case.
fn goldenCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const dir = args[2];
    var cases: std.ArrayList([]const u8) = .empty;
    if (Gd.isCase(a, dir)) {
        try cases.append(a, dir);
    } else {
        var d = std.fs.cwd().openDir(dir, .{ .iterate = true }) catch
            fail(try std.fmt.allocPrint(a, "testoor golden: no such folder: {s}" ++ "\n", .{dir}));
        defer d.close();
        var names: std.ArrayList([]const u8) = .empty;
        var it = d.iterate();
        while (try it.next()) |e| {
            if (e.kind != .directory) continue;
            if (e.name[0] == '.' or e.name[0] == '_') continue;
            try names.append(a, try a.dupe(u8, e.name));
        }
        std.mem.sort([]const u8, names.items, {}, struct {
            fn lt(_: void, x: []const u8, y: []const u8) bool {
                return std.mem.lessThan(u8, x, y);
            }
        }.lt);
        for (names.items) |n| {
            // written with / on every system, so the line a person reads is the same everywhere
            const base = try std.fmt.allocPrint(a, "{s}/{s}", .{ std.mem.trimRight(u8, dir, "/\\"), n });
            if (Gd.isCase(a, base)) try cases.append(a, base);
        }
    }
    if (cases.items.len == 0)
        fail(try std.fmt.allocPrint(a, "testoor golden: {s} holds no case; a case is a folder that holds record.json, output.txt and meta.json" ++ "\n", .{dir}));
    var differ: usize = 0;
    for (cases.items) |base| {
        const c = Gd.check(a, base) catch |e| {
            differ += 1;
            say(try std.fmt.allocPrint(a, "CANNOT   {s}  {s}" ++ "\n", .{ base, @errorName(e) }));
            continue;
        };
        if (c.diff) |d| {
            differ += 1;
            var col: usize = 0;
            while (col < d.stored.len and col < d.now.len and d.stored[col] == d.now[col]) col += 1;
            say(try std.fmt.allocPrint(a, "DIFFERS  {s}  {s}, line {d}" ++ "\n" ++ "  stored: {s}" ++ "\n" ++ "  now:    {s}" ++ "\n", .{ base, c.file, d.line, try around(a, d.stored, col), try around(a, d.now, col) }));
        } else {
            say(try std.fmt.allocPrint(a, "SAME     {s}" ++ "\n", .{base}));
        }
    }
    sayErr(try std.fmt.allocPrint(a, "testoor golden: {d} case(s): {d} the same as their stored verdict, {d} different" ++ "\n", .{ cases.items.len, cases.items.len - differ, differ }));
    if (differ > 0) std.process.exit(1);
}

/// `testoor excursions`: the Verb / Verbed / VerbQ triples of a graph and the tour that walks their relations
/// (testoor_excursion.zig, TESTOOR_PROTOCOL_3.md 6.12). The record goes to `--out` or the standard output, the tour to
/// `--tour`, and a line saying what was found to the standard error.
fn excursionsCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const graph_file = args[2];
    var root: []const u8 = ".";
    var out: []const u8 = "";
    var tour: []const u8 = "";
    var only: std.ArrayList([]const u8) = .empty;
    var loads: std.ArrayList([]const u8) = .empty;
    var given: std.ArrayList(X.Given) = .empty;
    var opts = X.TourOpts{};
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--root")) {
            root = args[i + 1];
        } else if (eq(args[i], "--out")) {
            out = args[i + 1];
        } else if (eq(args[i], "--tour")) {
            tour = args[i + 1];
        } else if (eq(args[i], "--input")) {
            opts.input = args[i + 1];
        } else if (eq(args[i], "--show")) {
            opts.show = args[i + 1];
        } else if (eq(args[i], "--class")) {
            try only.append(a, args[i + 1]);
        } else if (eq(args[i], "--load")) {
            try loads.append(a, args[i + 1]);
        } else if (eq(args[i], "--domain")) {
            const v = args[i + 1];
            const at = std.mem.indexOfScalar(u8, v, '=') orelse
                fail(try std.fmt.allocPrint(a, "testoor excursions: --domain takes CLASS=NAME, not {s}" ++ "\n", .{v}));
            if (X.domainNamed(v[at + 1 ..]) == null)
                fail(try std.fmt.allocPrint(a, "testoor excursions: no domain is named {s}; the domains are texts, lists, lists of lists, lists of pairs, lists of numbers, lists of texts and numbers" ++ "\n", .{v[at + 1 ..]}));
            try given.append(a, .{ .class = v[0..at], .domain = v[at + 1 ..] });
        } else usage();
        i += 1;
    }
    if (loads.items.len == 0) {
        try loads.append(a, "../../stzBase.ring");
        try loads.append(a, "../_narrated.haro");
    }
    const graph_text = readText(a, graph_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor excursions: cannot read {s}: {s}" ++ "\n", .{ graph_file, @errorName(e) }));
    const g = G.fromValue(a, J.parse(a, graph_text) catch fail(try std.fmt.allocPrint(a, "testoor excursions: {s} is not JSON" ++ "\n", .{graph_file}))) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor excursions: {s} is not a graph record ({s})" ++ "\n", .{ graph_file, @errorName(e) }));
    const FromRoot = struct {
        fn read(ctx: *const anyopaque, al: std.mem.Allocator, file: []const u8) ?[]const u8 {
            const dir: *const []const u8 = @ptrCast(@alignCast(ctx));
            const path = std.fs.path.join(al, &.{ dir.*, file }) catch return null;
            return std.fs.cwd().readFileAlloc(al, path, 256 * 1024 * 1024) catch null;
        }
    };
    const f = try X.findFrom(a, g, .{ .ctx = @ptrCast(&root), .read = FromRoot.read }, only.items, given.items, opts.input);
    if (tour.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = tour, .data = try X.tourSourceWith(a, f, loads.items, given.items, opts) }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor excursions: cannot write {s}: {s}" ++ "\n", .{ tour, @errorName(e) }));
    }
    const text = try X.recordJson(a, f, graph_file);
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = text }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor excursions: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(text);
    }
    sayErr(try std.fmt.allocPrint(a, "testoor excursions: {d} triple(s) in {d} class(es); {d} walked, {d} claim(s); not walked: {d} take parameters, {d} of chance, {d} with no domain, {d} unread{s}{s}" ++ "\n", .{ f.triples.len, f.classes, f.walked, X.claimsOf(f), f.with_parameters, f.of_chance, f.no_domain, f.unread, if (tour.len > 0) "; the tour written to " else "", tour }));
}

/// the date of the clock, YYYY-MM-DD, in UTC
fn todayUtc(a: std.mem.Allocator) ![]const u8 {
    const es = std.time.epoch.EpochSeconds{ .secs = @intCast(std.time.timestamp()) };
    const yd = es.getEpochDay().calculateYearDay();
    const md = yd.calculateMonthDay();
    return std.fmt.allocPrint(a, "{d:0>4}-{d:0>2}-{d:0>2}", .{ yd.year, md.month.numeric(), md.day_index + 1 });
}

fn readRegistry(a: std.mem.Allocator, cmd: []const u8, file: []const u8) !Pc.Registry {
    const text = readText(a, file, 64 * 1024 * 1024) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor {s}: cannot read {s}: {s}" ++ "\n", .{ cmd, file, @errorName(e) }));
    return Pc.parse(a, text) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor {s}: {s} is not a registry of perceptions ({s})" ++ "\n", .{ cmd, file, @errorName(e) }));
}

/// `testoor perceptions`: the court over a registry of perceptions (testoor_perception.zig, TESTOOR_PROTOCOL_3.md 6.13) --
/// the counts by verdict and a finding for each entry still unperceived past its due date or signed by no one
fn perceptionsCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const file = args[2];
    var today: []const u8 = "";
    var out: []const u8 = "";
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--today")) {
            today = args[i + 1];
        } else if (eq(args[i], "--out")) {
            out = args[i + 1];
        } else usage();
        i += 1;
    }
    if (today.len == 0) today = try todayUtc(a);
    const r = try readRegistry(a, "perceptions", file);
    const text = try Pc.courtJson(a, r, file, today);
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = text }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor perceptions: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(text);
    }
    var n = [_]usize{ 0, 0, 0 };
    for (r.entries) |e| n[@intFromEnum(e.verdict)] += 1;
    const fs = try Pc.findings(a, r, today);
    sayErr(try std.fmt.allocPrint(a, "testoor perceptions: {d} entr(ies) on {s}: {d} yes, {d} no, {d} unperceived; {d} finding(s)" ++ "\n", .{ r.entries.len, today, n[0], n[1], n[2], fs.len }));
}

/// `testoor perceive`: a person's perception recorded in the registry, in their words. A yes or a no without who said it
/// and what they said is refused.
fn perceiveCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    if (args.len < 4) usage();
    const file = args[2];
    var rec = Pc.Record{ .id = args[3], .verdict = .unperceived, .by = "", .said = "", .date = "" };
    var have_verdict = false;
    var i: usize = 4;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--verdict")) {
            rec.verdict = Pc.Said.parse(v) orelse fail(try std.fmt.allocPrint(a, "testoor perceive: the verdict is yes, no or unperceived, not {s}" ++ "\n", .{v}));
            have_verdict = true;
        } else if (eq(args[i], "--by")) {
            rec.by = v;
        } else if (eq(args[i], "--said")) {
            rec.said = v;
        } else if (eq(args[i], "--date")) {
            rec.date = v;
        } else if (eq(args[i], "--sense")) {
            rec.sense = v;
        } else if (eq(args[i], "--artefact")) {
            rec.artefact = v;
        } else if (eq(args[i], "--act")) {
            rec.act = v;
        } else if (eq(args[i], "--due")) {
            rec.due = v;
        } else usage();
        i += 1;
    }
    if (!have_verdict) fail("testoor perceive: --verdict yes, no or unperceived is wanted\n");
    if (rec.verdict != .unperceived and rec.date.len == 0) rec.date = try todayUtc(a);
    // a registry not there yet is begun empty
    const r: Pc.Registry = if (std.fs.cwd().access(file, .{})) |_| try readRegistry(a, "perceive", file) else |_| .{};
    const r2 = Pc.record(a, r, rec) catch |e| switch (e) {
        error.PerceptionWithoutPersonOrWords => fail("testoor perceive: a yes or a no records who perceived it (--by) and what they said (--said)\n"),
        error.NewEntryWithoutArtefact => fail(try std.fmt.allocPrint(a, "testoor perceive: {s} is not in {s}; a new entry names its --artefact" ++ "\n", .{ rec.id, file })),
        else => return e,
    };
    std.fs.cwd().writeFile(.{ .sub_path = file, .data = try Pc.write(a, r2) }) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor perceive: cannot write {s}: {s}" ++ "\n", .{ file, @errorName(e) }));
    sayErr(try std.fmt.allocPrint(a, "testoor perceive: {s} is {s}{s}{s} in {s}" ++ "\n", .{ rec.id, rec.verdict.name(), if (rec.by.len > 0) ", by " else "", rec.by, file }));
}

/// `testoor inherit`: a folder of the library's tours copied, each tour's load of the library's entry made a load of the
/// subject's (testoor_inherit.zig, TESTOOR_PROTOCOL_3.md 6.14). Every other file is copied as it is, so a tour's helpers
/// come with it. The copy is walked with `testoor walk`, and `testoor inherited` compares the two logbooks.
fn inheritCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const folder = args[2];
    var subject: []const u8 = "";
    var into: []const u8 = "";
    var suffix: []const u8 = "_narrated.haro";
    var library: []const u8 = "stzBase.ring";
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--subject")) {
            subject = args[i + 1];
        } else if (eq(args[i], "--into")) {
            into = args[i + 1];
        } else if (eq(args[i], "--suffix")) {
            suffix = args[i + 1];
        } else if (eq(args[i], "--library")) {
            library = args[i + 1];
        } else usage();
        i += 1;
    }
    if (subject.len == 0 or into.len == 0) usage();
    const subject_abs = std.fs.cwd().realpathAlloc(a, subject) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor inherit: the subject {s} cannot be found: {s}" ++ "\n", .{ subject, @errorName(e) }));
    if (std.fs.cwd().openDir(into, .{ .iterate = true })) |d| {
        var dd = d;
        defer dd.close();
        var it = dd.iterate();
        if (try it.next()) |_| fail(try std.fmt.allocPrint(a, "testoor inherit: {s} is not empty; write into a fresh folder" ++ "\n", .{into}));
    } else |_| {}
    std.fs.cwd().makePath(into) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor inherit: cannot make {s}: {s}" ++ "\n", .{ into, @errorName(e) }));
    const into_abs = try std.fs.cwd().realpathAlloc(a, into);
    var src = std.fs.cwd().openDir(folder, .{ .iterate = true }) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor inherit: cannot open {s}: {s}" ++ "\n", .{ folder, @errorName(e) }));
    defer src.close();
    var walker = try src.walk(a);
    defer walker.deinit();
    var tours: usize = 0;
    var rewritten: usize = 0;
    var others: usize = 0;
    var bare: std.ArrayList([]const u8) = .empty;
    while (try walker.next()) |e| {
        const rel = try a.dupe(u8, e.path);
        const dest = try std.fs.path.join(a, &.{ into, rel });
        if (e.kind == .directory) {
            try std.fs.cwd().makePath(dest);
            continue;
        }
        if (e.kind != .file) continue;
        if (std.fs.path.dirname(dest)) |dd| try std.fs.cwd().makePath(dd);
        const text = try src.readFileAlloc(a, rel, 256 * 1024 * 1024);
        if (!std.mem.endsWith(u8, std.fs.path.basename(rel), suffix)) {
            try std.fs.cwd().writeFile(.{ .sub_path = dest, .data = text });
            others += 1;
            continue;
        }
        tours += 1;
        const dir_abs = try std.fs.path.join(a, &.{ into_abs, std.fs.path.dirname(rel) orelse "" });
        const relp = try std.fs.path.relative(a, dir_abs, subject_abs);
        for (relp) |*ch| {
            if (ch.* == '\\') ch.* = '/';
        }
        const r = try In.rewrite(a, text, library, relp);
        if (r.loads > 0) rewritten += 1 else try bare.append(a, rel);
        try std.fs.cwd().writeFile(.{ .sub_path = dest, .data = r.text });
    }
    var line = try std.fmt.allocPrint(a, "testoor inherit: {d} tour(s) copied into {s}, {d} with their load of {s} made a load of {s}; {d} other file(s) copied", .{ tours, into, rewritten, library, subject, others });
    if (bare.items.len > 0) {
        line = try std.fmt.allocPrint(a, "{s}; {d} tour(s) load no {s}, so nothing in them is the library's to inherit:", .{ line, bare.items.len, library });
        for (bare.items) |b| line = try std.fmt.allocPrint(a, "{s} {s}", .{ line, b });
    }
    sayErr(try std.fmt.allocPrint(a, "{s}" ++ "\n", .{line}));
}

/// `testoor inherited`: the library's logbook beside the subject's, claim by claim -- held, broken, gained, same, moved,
/// missing -- and a finding for each claim the library keeps and the subject does not
fn inheritedCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    if (args.len < 4) usage();
    var out: []const u8 = "";
    var i: usize = 4;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--out")) {
            out = args[i + 1];
        } else usage();
        i += 1;
    }
    var logs: [2]J.Value = undefined;
    for (args[2..4], 0..) |f, k| {
        const text = readText(a, f, 1 << 30) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor inherited: cannot read {s}: {s}" ++ "\n", .{ f, @errorName(e) }));
        logs[k] = J.parse(a, text) catch fail(try std.fmt.allocPrint(a, "testoor inherited: {s} is not JSON" ++ "\n", .{f}));
    }
    const c = try In.compare(a, logs[0], logs[1]);
    const text = try In.recordJson(a, c, args[2], args[3]);
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = text }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor inherited: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(text);
    }
    const n = c.counts;
    sayErr(try std.fmt.allocPrint(a, "testoor inherited: {d} held, {d} broken, {d} gained, {d} same, {d} moved, {d} missing; {d} tour(s) missing, {d} ending(s) changed" ++ "\n", .{ n[0], n[1], n[2], n[3], n[4], n[5], c.tours_missing.len, c.endings.len }));
}

fn readJsonFile(a: std.mem.Allocator, cmd: []const u8, file: []const u8) !J.Value {
    const text = readText(a, file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor {s}: cannot read {s}: {s}" ++ "\n", .{ cmd, file, @errorName(e) }));
    return J.parse(a, text) catch fail(try std.fmt.allocPrint(a, "testoor {s}: {s} is not JSON" ++ "\n", .{ cmd, file }));
}

fn readGraphFile(a: std.mem.Allocator, cmd: []const u8, file: []const u8) !G.Graph {
    return G.fromValue(a, try readJsonFile(a, cmd, file)) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor {s}: {s} is not a graph record ({s})" ++ "\n", .{ cmd, file, @errorName(e) }));
}

fn writeOrSay(a: std.mem.Allocator, cmd: []const u8, out: []const u8, text: []const u8) !void {
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = text }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor {s}: cannot write {s}: {s}" ++ "\n", .{ cmd, out, @errorName(e) }));
    } else {
        say(text);
    }
}

const ExplainCtx = struct { root: []const u8, repo: []const u8 };

/// `testoor explain`: each red tour of a logbook, with the line that walks it again and what it points at -- a proposal,
/// never a verdict (testoor_explain.zig, TESTOOR_PROTOCOL_3.md 6.16)
fn explainCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const log_file = args[2];
    var graph_file: []const u8 = "";
    var out: []const u8 = "";
    var ctx = ExplainCtx{ .root = ".", .repo = "" };
    var top: usize = 8;
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--graph")) {
            graph_file = args[i + 1];
        } else if (eq(args[i], "--root")) {
            ctx.root = args[i + 1];
        } else if (eq(args[i], "--repo")) {
            ctx.repo = args[i + 1];
        } else if (eq(args[i], "--out")) {
            out = args[i + 1];
        } else if (eq(args[i], "--top")) {
            top = parseCount(a, "--top", args[i + 1]);
        } else usage();
        i += 1;
    }
    if (graph_file.len == 0) usage();
    const log = try readJsonFile(a, "explain", log_file);
    const g = try readGraphFile(a, "explain", graph_file);
    const L2 = struct {
        fn source(c: *const anyopaque, al: std.mem.Allocator, file: []const u8) ?[]const u8 {
            const x: *const ExplainCtx = @ptrCast(@alignCast(c));
            // a tour's path is read as it is; a graph's file under the root
            if (std.fs.cwd().readFileAlloc(al, file, 64 * 1024 * 1024)) |t| return t else |_| {}
            const p = std.fs.path.join(al, &.{ x.root, file }) catch return null;
            return std.fs.cwd().readFileAlloc(al, p, 64 * 1024 * 1024) catch null;
        }
        fn history(c: *const anyopaque, al: std.mem.Allocator, file: []const u8) ?[]const u8 {
            const x: *const ExplainCtx = @ptrCast(@alignCast(c));
            // the graph's path, as git reads it from the folder --repo names (the library's own, for a copy of it)
            if (x.repo.len == 0) return null;
            const argv = [_][]const u8{ "git", "-C", x.repo, "log", "-1", "--format=%h %ad %s", "--date=short", "--", file };
            const r = std.process.Child.run(.{ .allocator = al, .argv = &argv, .max_output_bytes = 1 << 20 }) catch return null;
            return std.mem.trim(u8, r.stdout, " \r\n");
        }
    };
    const ex = try Xp.explain(a, log, g, .{ .ctx = @ptrCast(&ctx), .source = L2.source, .history = L2.history }, top);
    try writeOrSay(a, "explain", out, try Xp.explainJson(a, ex, log_file));
    var reds: usize = 0;
    var sus: usize = 0;
    for (ex) |e| {
        reds += e.red.len;
        sus += e.suspects.len;
    }
    sayErr(try std.fmt.allocPrint(a, "testoor explain: {d} red tour(s), {d} red claim(s), {d} suspect(s) named; proposals only, no verdict changed" ++ "\n", .{ ex.len, reds, sus }));
}

/// `testoor incidents`: a logbook's run added to a store of incidents (`--add`), or the store read back as each tour's
/// history in the order of its risk
fn incidentsCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const store = args[2];
    var add: []const u8 = "";
    var at: []const u8 = "";
    var out: []const u8 = "";
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--add")) {
            add = args[i + 1];
        } else if (eq(args[i], "--at")) {
            at = args[i + 1];
        } else if (eq(args[i], "--out")) {
            out = args[i + 1];
        } else usage();
        i += 1;
    }
    if (add.len > 0) {
        if (at.len == 0) at = try todayUtc(a);
        const line = try Xp.incidentLine(a, try readJsonFile(a, "incidents", add), add, at);
        const f = std.fs.cwd().openFile(store, .{ .mode = .read_write }) catch |e| switch (e) {
            error.FileNotFound => try std.fs.cwd().createFile(store, .{}),
            else => fail(try std.fmt.allocPrint(a, "testoor incidents: cannot open {s}: {s}" ++ "\n", .{ store, @errorName(e) })),
        };
        defer f.close();
        try f.seekFromEnd(0);
        try f.writeAll(line);
        sayErr(try std.fmt.allocPrint(a, "testoor incidents: the run of {s} added to {s}, at {s}" ++ "\n", .{ add, store, at }));
        return;
    }
    const text = readText(a, store, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor incidents: cannot read {s}: {s}" ++ "\n", .{ store, @errorName(e) }));
    const hs = try Xp.histories(a, text);
    try writeOrSay(a, "incidents", out, try Xp.historiesJson(a, hs, store));
    var red: usize = 0;
    var fragile: usize = 0;
    for (hs) |h| {
        if (h.red_runs > 0) red += 1;
        fragile += h.fragile.len;
    }
    sayErr(try std.fmt.allocPrint(a, "testoor incidents: {d} tour(s), {d} red in some run, {d} fragile stop(s); the first to walk: {s}" ++ "\n", .{ hs.len, red, fragile, if (hs.len > 0) hs[0].file else "none" }));
}

/// `testoor map`: the graph's files as cells of an SVG, coloured by the worst state of the tours that ran them
fn mapCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const log_file = args[2];
    var graph_file: []const u8 = "";
    var out: []const u8 = "";
    var title: []const u8 = "";
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--graph")) {
            graph_file = args[i + 1];
        } else if (eq(args[i], "--out")) {
            out = args[i + 1];
        } else if (eq(args[i], "--title")) {
            title = args[i + 1];
        } else usage();
        i += 1;
    }
    if (graph_file.len == 0) usage();
    const g = try readGraphFile(a, "map", graph_file);
    const cs = try Xp.cells(a, try readJsonFile(a, "map", log_file), g);
    try writeOrSay(a, "map", out, try Xp.mapSvg(a, cs, if (title.len > 0) title else g.subject));
    var n = [_]usize{ 0, 0, 0, 0, 0, 0 };
    const names = [_][]const u8{ "kept", "diverged", "unreached", "unjudged", "unperceived", "" };
    for (cs) |c| {
        for (names, 0..) |nm, k| {
            if (std.mem.eql(u8, c.state, nm)) n[k] += 1;
        }
    }
    sayErr(try std.fmt.allocPrint(a, "testoor map: {d} file(s): {d} kept, {d} diverged, {d} unreached, {d} unjudged, {d} unperceived, {d} no tour ran" ++ "\n", .{ cs.len, n[0], n[1], n[2], n[3], n[4], n[5] }));
}

fn readerFromRoot(root: *const []const u8) M.Reader {
    const FromRoot = struct {
        fn read(ctx: *const anyopaque, al: std.mem.Allocator, file: []const u8) ?[]const u8 {
            const dir: *const []const u8 = @ptrCast(@alignCast(ctx));
            const path = std.fs.path.join(al, &.{ dir.*, file }) catch return null;
            return std.fs.cwd().readFileAlloc(al, path, 256 * 1024 * 1024) catch null;
        }
    };
    return .{ .ctx = @ptrCast(root), .read = FromRoot.read };
}

/// `testoor invariants`: invariants declared on kinds of methods, claimed of each method they reach, as a tour
fn invariantsCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const graph_file = args[2];
    var rules_file: []const u8 = "";
    var root: []const u8 = ".";
    var out: []const u8 = "";
    var tour: []const u8 = "";
    var only: std.ArrayList([]const u8) = .empty;
    var loads: std.ArrayList([]const u8) = .empty;
    var given: std.ArrayList(X.Given) = .empty;
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--rules")) {
            rules_file = v;
        } else if (eq(args[i], "--root")) {
            root = v;
        } else if (eq(args[i], "--out")) {
            out = v;
        } else if (eq(args[i], "--tour")) {
            tour = v;
        } else if (eq(args[i], "--class")) {
            try only.append(a, v);
        } else if (eq(args[i], "--load")) {
            try loads.append(a, v);
        } else if (eq(args[i], "--domain")) {
            const at = std.mem.indexOfScalar(u8, v, '=') orelse fail("testoor invariants: --domain takes CLASS=NAME\n");
            try given.append(a, .{ .class = v[0..at], .domain = v[at + 1 ..] });
        } else usage();
        i += 1;
    }
    if (rules_file.len == 0) usage();
    if (loads.items.len == 0) {
        try loads.append(a, "../../stzBase.ring");
        try loads.append(a, "../_narrated.haro");
    }
    const rv = try readJsonFile(a, "invariants", rules_file);
    var rules: std.ArrayList(X.Invariant) = .empty;
    if (rv.get("rules")) |rs| for (rs.items()) |r| {
        try rules.append(a, .{ .name = if (r.get("name")) |x| x.str_() else "", .prefix = if (r.get("prefix")) |x| x.str_() else "", .holds = if (r.get("holds")) |x| x.str_() else "true" });
    };
    if (rules.items.len == 0) fail(try std.fmt.allocPrint(a, "testoor invariants: {s} declares no rule" ++ "\n", .{rules_file}));
    const g = try readGraphFile(a, "invariants", graph_file);
    const sites = try X.invariantSites(a, g, readerFromRoot(&root), rules.items, only.items, given.items);
    if (tour.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = tour, .data = try X.invariantTour(a, sites, rules.items, loads.items, given.items, g.subject) }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor invariants: cannot write {s}: {s}" ++ "\n", .{ tour, @errorName(e) }));
    }
    try writeOrSay(a, "invariants", out, try X.invariantsJson(a, sites, rules.items, graph_file, given.items));
    var walked: usize = 0;
    for (sites) |s| {
        if (s.walked) walked += 1;
    }
    sayErr(try std.fmt.allocPrint(a, "testoor invariants: {d} rule(s) reach {d} method(s), {d} walked{s}{s}" ++ "\n", .{ rules.items.len, sites.len, walked, if (tour.len > 0) "; the tour written to " else "", tour }));
}

/// `testoor bind`: the nodes a promise in words may be about, proposed; `--confirm ID --by NAME --store FILE` records a
/// person's binding
fn bindCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    if (args.len < 4) usage();
    const graph_file = args[2];
    const sentence = args[3];
    var top: usize = 8;
    var confirm: []const u8 = "";
    var by: []const u8 = "";
    var store: []const u8 = "";
    var out: []const u8 = "";
    var i: usize = 4;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--top")) {
            top = parseCount(a, "--top", v);
        } else if (eq(args[i], "--confirm")) {
            confirm = v;
        } else if (eq(args[i], "--by")) {
            by = v;
        } else if (eq(args[i], "--store")) {
            store = v;
        } else if (eq(args[i], "--out")) {
            out = v;
        } else usage();
        i += 1;
    }
    const g = try readGraphFile(a, "bind", graph_file);
    if (confirm.len > 0) {
        if (std.mem.trim(u8, by, " ").len == 0 or store.len == 0) fail("testoor bind: a binding is a person's: --confirm takes --by NAME and --store FILE\n");
        if (g.indexOf(confirm) == null) fail(try std.fmt.allocPrint(a, "testoor bind: {s} is no node of {s}" ++ "\n", .{ confirm, graph_file }));
        const f = std.fs.cwd().openFile(store, .{ .mode = .read_write }) catch |e| switch (e) {
            error.FileNotFound => try std.fs.cwd().createFile(store, .{}),
            else => fail(try std.fmt.allocPrint(a, "testoor bind: cannot open {s}: {s}" ++ "\n", .{ store, @errorName(e) })),
        };
        defer f.close();
        try f.seekFromEnd(0);
        try f.writeAll(try Pp.bindingLine(a, sentence, confirm, by, try todayUtc(a)));
        sayErr(try std.fmt.allocPrint(a, "testoor bind: \"{s}\" bound to {s} by {s}, in {s}" ++ "\n", .{ sentence, confirm, by, store }));
        return;
    }
    const ps = try Pp.propose(a, g, sentence, top);
    try writeOrSay(a, "bind", out, try Pp.proposalsJson(a, sentence, ps));
    sayErr(try std.fmt.allocPrint(a, "testoor bind: {d} node(s) proposed for \"{s}\"{s}{s}; proposals only, a person confirms one" ++ "\n", .{ ps.len, sentence, if (ps.len > 0) ", first " else "", if (ps.len > 0) ps[0].id else "" }));
}

/// `testoor draft`: six lines for a node no tour walks, the claim left to a person
fn draftCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const graph_file = args[2];
    var node: []const u8 = "";
    var root: []const u8 = ".";
    var entry: []const u8 = "../../stzBase.ring";
    var out: []const u8 = "";
    var given: std.ArrayList(X.Given) = .empty;
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--node")) {
            node = v;
        } else if (eq(args[i], "--root")) {
            root = v;
        } else if (eq(args[i], "--load")) {
            entry = v;
        } else if (eq(args[i], "--out")) {
            out = v;
        } else if (eq(args[i], "--domain")) {
            const at = std.mem.indexOfScalar(u8, v, '=') orelse fail("testoor draft: --domain takes CLASS=NAME\n");
            try given.append(a, .{ .class = v[0..at], .domain = v[at + 1 ..] });
        } else usage();
        i += 1;
    }
    if (node.len == 0) usage();
    const g = try readGraphFile(a, "draft", graph_file);
    const at = g.indexOf(node) orelse fail(try std.fmt.allocPrint(a, "testoor draft: {s} is no node of {s}" ++ "\n", .{ node, graph_file }));
    const n = g.nodes[at];
    const rd = readerFromRoot(&root);
    const src = rd.read(rd.ctx, a, n.file);
    var arity: ?i64 = null;
    if (src) |s| {
        var k: i64 = 1;
        var it = std.mem.splitScalar(u8, s, '\n');
        while (it.next()) |l| : (k += 1) {
            if (k == n.line) {
                arity = X.arityOf(l);
                break;
            }
        }
    }
    const text = try Pp.draft(a, g, node, src, arity, entry, given.items);
    try writeOrSay(a, "draft", out, text);
    sayErr(try std.fmt.allocPrint(a, "testoor draft: six lines for {s} ({s}:{d}){s}{s}; the claim is the person's to write" ++ "\n", .{ node, n.file, n.line, if (out.len > 0) ", written to " else "", out }));
}

/// `testoor exhaust`: one tour walked on every schedule of its weather's picks up to a depth (testoor_exhaust.zig,
/// TESTOOR_PROTOCOL_3.md 6.17); grade 4 when every one is kept
fn exhaustCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const tour = args[2];
    var haro: []const u8 = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro";
    var picks: usize = 0;
    var depth: usize = 6;
    var seed: f64 = 5;
    var timeout: f64 = 120_000;
    var start: f64 = 1_200_000;
    var out: []const u8 = "";
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--picks")) {
            picks = parseCount(a, "--picks", v);
        } else if (eq(args[i], "--depth")) {
            depth = parseCount(a, "--depth", v);
        } else if (eq(args[i], "--seed")) {
            seed = @floatFromInt(parseCount(a, "--seed", v));
        } else if (eq(args[i], "--haro")) {
            haro = v;
        } else if (eq(args[i], "--timeout")) {
            timeout = @floatFromInt(parseCount(a, "--timeout", v));
        } else if (eq(args[i], "--start")) {
            start = @floatFromInt(parseCount(a, "--start", v));
        } else if (eq(args[i], "--out")) {
            out = v;
        } else usage();
        i += 1;
    }
    if (picks == 0 or depth == 0 or depth > 6) fail("testoor exhaust: --picks N (1 or more) and --depth K (1 to 6, the ticks a pick can take) are wanted\n");
    const n = Ex.count(picks, depth) orelse fail(try std.fmt.allocPrint(a, "testoor exhaust: {d} picks to depth {d} is more than {d} schedules; lower the depth" ++ "\n", .{ picks, depth, Ex.max_schedules }));
    var spec = try R.haroTour(a, std.fs.path.dirname(tour) orelse ".", std.fs.path.basename(tour), haro);
    var ws: std.ArrayList(Ex.Walked) = .empty;
    const t0 = std.time.milliTimestamp();
    for (0..n) |k| {
        const sch = try Ex.nth(a, k, picks, depth);
        const env = [_]W.Env{.{ .key = Ck.schedule_var, .value = try Ex.text(a, sch) }};
        spec.env = &env;
        const w = try R.walkOnceSaid(a, spec, seed, timeout, start, null);
        try ws.append(a, .{ .schedule = sch, .state = w.tour.run.state.name(), .verdict = try R.signature(a, w.tour) });
        if (k == 0 or (k + 1) % 16 == 0 or k + 1 == n) sayErr(try std.fmt.allocPrint(a, "testoor exhaust: {d}/{d} schedules walked ({d} s)" ++ "\n", .{ k + 1, n, @divTrunc(std.time.milliTimestamp() - t0, 1000) }));
    }
    const rec = try Ex.recordJson(a, tour, picks, depth, seed, ws.items);
    try writeOrSay(a, "exhaust", out, rec);
    var kept: usize = 0;
    for (ws.items) |w| {
        if (std.mem.eql(u8, w.state, "kept")) kept += 1;
    }
    sayErr(try std.fmt.allocPrint(a, "testoor exhaust: {d} of {d} schedule(s) kept: {s}" ++ "\n", .{ kept, n, if (kept == n) "grade 4, exhausted inside the bound" else "refuted; the first counterexample is in the record" }));
    // a schedule that did not keep its claims is a claim refuted, as a run exits 1 for one (protocol 2, 6.17)
    if (kept < n) std.process.exit(1);
}

/// `testoor property`: one tour walked once for each input of a domain, its input in TESTOOR_INPUT (testoor_property.zig,
/// walkInputs; TESTOOR_PROTOCOL_3.md 4.7). Grade 4 when it held on every value of the domain, 3 when it held on every
/// input tried of a larger one; else the counterexample, shrunk to the smallest input that still fails
fn propertyCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const tour = args[2];
    var haro: []const u8 = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro";
    var domain: []const u8 = "";
    var id: []const u8 = "";
    var tries: usize = 100;
    var seed: f64 = 5;
    var timeout: f64 = 120_000;
    var start: f64 = 1_200_000;
    var out: []const u8 = "";
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--domain")) {
            domain = v;
        } else if (eq(args[i], "--id")) {
            id = v;
        } else if (eq(args[i], "--tries")) {
            tries = parseCount(a, "--tries", v);
        } else if (eq(args[i], "--seed")) {
            seed = @floatFromInt(parseCount(a, "--seed", v));
        } else if (eq(args[i], "--haro")) {
            haro = v;
        } else if (eq(args[i], "--timeout")) {
            timeout = @floatFromInt(parseCount(a, "--timeout", v));
        } else if (eq(args[i], "--start")) {
            start = @floatFromInt(parseCount(a, "--start", v));
        } else if (eq(args[i], "--out")) {
            out = v;
        } else usage();
        i += 1;
    }
    if (domain.len == 0) fail("testoor property: --domain \"NAME KIND ...\" is wanted (TESTOOR_PROTOCOL_3.md 4.1)\n");
    if (tries == 0 or tries > Pr.max_runs) fail(try std.fmt.allocPrint(a, "testoor property: --tries is 1 to {d}" ++ "\n", .{Pr.max_runs}));
    if (id.len == 0) {
        const base = std.fs.path.basename(tour);
        id = if (std.mem.lastIndexOfScalar(u8, base, '.')) |dot| base[0..dot] else base;
    }
    std.fs.cwd().access(tour, .{}) catch fail(try std.fmt.allocPrint(a, "testoor property: no such tour: {s}" ++ "\n", .{tour}));
    const Ctx = struct {
        spec: R.TourSpec,
        seed: f64,
        timeout: f64,
        start: f64,
        /// how the last run that did not hold ended: `diverged` when its claim had another result, `broke` when the
        /// program stopped, and so on -- the counterexample's line says it, so a run that never started is not read
        /// as a claim refuted
        failed: []const u8 = "",
        fn holds(ctx: *anyopaque, al: std.mem.Allocator, input_json: []const u8) anyerror!bool {
            const self: *@This() = @ptrCast(@alignCast(ctx));
            const env = try al.alloc(W.Env, 1);
            env[0] = .{ .key = Pr.input_var, .value = input_json };
            self.spec.env = env;
            const w = try R.walkOnceSaid(al, self.spec, self.seed, self.timeout, self.start, null);
            const st = w.tour.run.state.name();
            if (std.mem.eql(u8, st, "kept")) return true;
            self.failed = st;
            return false;
        }
    };
    var ctx = Ctx{ .spec = try R.haroTour(a, std.fs.path.dirname(tour) orelse ".", std.fs.path.basename(tour), haro), .seed = seed, .timeout = timeout, .start = start };
    const t0 = std.time.milliTimestamp();
    const w = Pr.walkInputs(a, id, domain, seed, tries, .{ .ctx = @ptrCast(&ctx), .holds = Ctx.holds }) catch |e| switch (e) {
        error.BadDomain => fail(try std.fmt.allocPrint(a, "testoor property: the domain cannot be read: {s}" ++ "\n", .{domain})),
        else => return e,
    };
    try writeOrSay(a, "property", out, try std.fmt.allocPrint(a, "{s}" ++ "\n", .{try Pr.walkedJson(a, tour, w)}));
    const secs = @divTrunc(std.time.milliTimestamp() - t0, 1000);
    if (w.record.held) {
        if (w.record.exhaustive) {
            sayErr(try std.fmt.allocPrint(a, "testoor property: {s} held on {d} of {d} inputs, every value of the domain: grade 4, exhausted inside the bound ({d} runs, {d} s)" ++ "\n", .{ id, w.record.tried, w.record.of.?, w.runs, secs }));
        } else {
            sayErr(try std.fmt.allocPrint(a, "testoor property: {s} held on {d} inputs, seed {d}: grade 3, generalised ({d} runs, {d} s)" ++ "\n", .{ id, w.record.tried, @as(i64, @intFromFloat(seed)), w.runs, secs }));
        }
    } else {
        var cb = T.Buf.init(a);
        try Pr.writeValue(&cb, w.record.counterexample.?);
        var fb = T.Buf.init(a);
        try Pr.writeValue(&fb, w.found.?);
        sayErr(try std.fmt.allocPrint(a, "testoor property: {s} did not hold: counterexample {s}, the run's state {s}, after {d} shrink(s) from {s}, the input {d} of those tried ({d} runs, {d} s)" ++ "\n", .{ id, try cb.done(), ctx.failed, w.record.shrinks.?, try fb.done(), w.record.tried, w.runs, secs }));
        std.process.exit(1);
    }
}

/// `testoor cases FILE.json`: the tests of a language declared in Haro, read as one tour (testoor_cases.zig,
/// TESTOOR_ON_HARO.md rungs 1 and 2). It prints Testoor's own protocol lines, so `testoor walk ROOT --cases` judges it as
/// any self-describing tour; run alone, its lines can be read as they are.
fn casesCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const file = args[2];
    var haro: []const u8 = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro";
    var twin: ?[]const u8 = null;
    var courts: []const u8 = "";
    var language: []const u8 = "";
    var timeout: f64 = 120_000;
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--haro")) {
            haro = v;
        } else if (eq(args[i], "--twin")) {
            twin = v;
        } else if (eq(args[i], "--courts")) {
            courts = v;
        } else if (eq(args[i], "--language")) {
            language = v;
        } else if (eq(args[i], "--timeout")) {
            timeout = @floatFromInt(parseCount(a, "--timeout", v));
        } else usage();
        i += 1;
    }
    // the courts stand in the folder above the case file's own (Haro's layout: spike/vNN/court_cases.json)
    if (courts.len == 0) courts = std.fs.path.dirname(std.fs.path.dirname(file) orelse ".") orelse ".";
    const text = readText(a, file, 64 * 1024 * 1024) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor cases: cannot read {s} ({s})" ++ "\n", .{ file, @errorName(e) }));
    const cs = Cs.read(a, text) catch fail(try std.fmt.allocPrint(a, "testoor cases: {s} is not a case file: a cases list, each with an id and a verb" ++ "\n", .{file}));
    if (language.len == 0) language = (try Cs.languageOf(a, cs, courts)) orelse
        fail(try std.fmt.allocPrint(a, "testoor cases: the language of {s} is not found: no meta case names its declaration, and no sentence's extension has a court in {s}; name it with --language" ++ "\n", .{ file, courts }));
    var buf: [4096]u8 = undefined;
    var fw = g_out.writer(&buf);
    try Cs.tour(a, .{ .haro = haro, .twin = twin, .courts = courts, .language = language, .timeout_ms = timeout }, cs, &fw.interface);
    try fw.interface.flush();
}

/// `testoor varies`: what can make two runs differ, for every function of a Haro unit (testoor_varies.zig,
/// TESTOOR_ON_HARO.md rung 4): the checker's facts (`haro check --facts`) followed on Testoor's graph (`haro graph`)
fn variesCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    var haro: []const u8 = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro";
    var file: []const u8 = "";
    var graph_file: []const u8 = "";
    var facts_file: []const u8 = "";
    var log_file: []const u8 = "";
    var out: []const u8 = "";
    var i: usize = 2;
    while (i < args.len) : (i += 1) {
        if (i + 1 < args.len and eq(args[i], "--haro")) {
            haro = args[i + 1];
            i += 1;
        } else if (i + 1 < args.len and eq(args[i], "--graph")) {
            graph_file = args[i + 1];
            i += 1;
        } else if (i + 1 < args.len and eq(args[i], "--facts")) {
            facts_file = args[i + 1];
            i += 1;
        } else if (i + 1 < args.len and eq(args[i], "--logbook")) {
            log_file = args[i + 1];
            i += 1;
        } else if (i + 1 < args.len and eq(args[i], "--out")) {
            out = args[i + 1];
            i += 1;
        } else if (file.len == 0 and !std.mem.startsWith(u8, args[i], "--")) {
            file = args[i];
        } else usage();
    }
    if ((graph_file.len == 0) != (facts_file.len == 0)) fail("testoor varies: --graph and --facts go together; or give a .haro unit\n");
    if (file.len == 0 and graph_file.len == 0) usage();
    var graph_text: []const u8 = undefined;
    var facts_text: []const u8 = undefined;
    if (graph_file.len > 0) {
        graph_text = readText(a, graph_file, 1 << 30) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor varies: cannot read {s}: {s}" ++ "\n", .{ graph_file, @errorName(e) }));
        facts_text = readText(a, facts_file, 1 << 30) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor varies: cannot read {s}: {s}" ++ "\n", .{ facts_file, @errorName(e) }));
    } else {
        std.fs.cwd().access(file, .{}) catch fail(try std.fmt.allocPrint(a, "testoor varies: no such file: {s}" ++ "\n", .{file}));
        const dir = std.fs.path.dirname(file) orelse ".";
        const base = std.fs.path.basename(file);
        const gr = std.process.Child.run(.{ .allocator = a, .argv = &.{ haro, "graph", base }, .cwd = dir, .max_output_bytes = 1 << 30 }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor varies: cannot run {s}: {s}" ++ "\n", .{ haro, @errorName(e) }));
        if (std.mem.indexOf(u8, gr.stdout, "FILE|") == null)
            fail(try std.fmt.allocPrint(a, "testoor varies: haro graph printed no unit for {s}" ++ "\n" ++ "{s}", .{ file, gr.stderr }));
        graph_text = try Hg.fromLines(a, gr.stdout, dir);
        const fr = std.process.Child.run(.{ .allocator = a, .argv = &.{ haro, "check", "--facts", base }, .cwd = dir, .max_output_bytes = 1 << 30 }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor varies: cannot run {s}: {s}" ++ "\n", .{ haro, @errorName(e) }));
        facts_text = fr.stdout;
    }
    const gd = J.parse(a, graph_text) catch fail("testoor varies: the graph is not a JSON document\n");
    const g = G.fromValue(a, gd) catch fail("testoor varies: the graph is not a graph record\n");
    const fd = J.parse(a, facts_text) catch fail("testoor varies: the facts are not a JSON document (haro check --facts)\n");
    const sd = Va.seedsFromFacts(a, fd, g) catch fail("testoor varies: the facts hold no functions (haro check --facts)\n");
    const r = try Va.compute(a, g, sd);
    // with a run's record: for each tour, the functions it ran that can make two runs differ
    var tours: ?[]const Va.TourVary = null;
    if (log_file.len > 0) {
        const lt = readText(a, log_file, 1 << 30) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor varies: cannot read {s}: {s}" ++ "\n", .{ log_file, @errorName(e) }));
        const ld = J.parse(a, lt) catch fail("testoor varies: the logbook is not a JSON document\n");
        tours = try Va.toursReached(a, r, g, ld);
    }
    try writeOrSay(a, "varies", out, try Va.recordJsonWith(a, r, tours));
    if (tours) |tv| for (tv) |t| {
        var tb = T.Buf.init(a);
        for (t.reached, 0..) |rc, k| {
            if (k > 0) try tb.s("; ");
            try tb.s(try std.fmt.allocPrint(a, "{s}: {d} function(s)", .{ rc.kind, rc.functions.len }));
        }
        var ub = T.Buf.init(a);
        for (t.uncontrolled, 0..) |u, k| {
            if (k > 0) try ub.s("; ");
            try ub.s(try std.fmt.allocPrint(a, "{s} ({s})", .{ u.kind, u.why }));
        }
        const unc = if (t.uncontrolled.len == 0) "" else try std.fmt.allocPrint(a, "; NOT CONTROLLED: {s}", .{try ub.done()});
        sayErr(try std.fmt.allocPrint(a, "testoor varies: {s} reached {s}{s}" ++ "\n", .{ t.file, if (t.reached.len == 0) "nothing that can vary" else try tb.done(), unc }));
    };
    var b = T.Buf.init(a);
    for (try Va.tally(a, r), 0..) |t, k| {
        if (k > 0) try b.s(", ");
        try b.s(try std.fmt.allocPrint(a, "{d} by {s}", .{ t.n, t.kind }));
    }
    var may: usize = 0;
    var open: usize = 0;
    for (r.listed) |f| {
        if (f.may_vary) may += 1;
        if (f.open_reach) open += 1;
    }
    sayErr(try std.fmt.allocPrint(a, "testoor varies: {d} of {d} functions can make two runs differ ({s}); {d} may, the facts giving one reason; {d} reach a call by a name built while running; {d} impure functions of the facts not in the graph" ++ "\n", .{
        Va.varyCount(r), r.functions, try b.done(), may, open, r.unjoined.len,
    }));
}

fn sayErr(s: []const u8) void {
    std.fs.File.stderr().writeAll(s) catch {};
}

/// a tour's place in the order its mutants are walked in: its wall time in the logbook, then its name
const Order = struct { ms: f64, file: []const u8 };

/// `testoor mutate`: the mutants of a plan walked (testoor_mutant.zig, TESTOOR_PROTOCOL_3.md 6.11), from the folder the plan's
/// tours are named from, inside the copy `mutants --into` wrote. Each tour is walked first with no mutant on: one whose
/// verdict is not the logbook's is unsteady and judges nothing. Then each mutant, by the steady tours that ran its function,
/// fastest in the logbook first, until one's verdict changes; each walk is held to three times its baseline and half a minute. The record goes to `--out` or the standard output, and a line for each mutant
/// to the standard error as it is judged.
fn mutateCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    const plan_file = args[2];
    var haro: []const u8 = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro";
    var out: []const u8 = "";
    var timeout: f64 = 600_000;
    var start: f64 = 1_200_000;
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (i + 1 >= args.len) usage();
        if (eq(args[i], "--haro")) {
            haro = args[i + 1];
        } else if (eq(args[i], "--out")) {
            out = args[i + 1];
        } else if (eq(args[i], "--timeout")) {
            timeout = @floatFromInt(parseCount(a, "--timeout", args[i + 1]));
        } else if (eq(args[i], "--start")) {
            start = @floatFromInt(parseCount(a, "--start", args[i + 1]));
        } else usage();
        i += 1;
    }
    const plan_text = readText(a, plan_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor mutate: cannot read {s}: {s}" ++ "\n", .{ plan_file, @errorName(e) }));
    const plan = J.parse(a, plan_text) catch fail(try std.fmt.allocPrint(a, "testoor mutate: {s} is not JSON" ++ "\n", .{plan_file}));
    const seed: f64 = if (plan.get("seed")) |x| x.num_() else 0;
    const none: []const J.Value = &.{};
    const tours = if (plan.get("tours")) |x| x.items() else none;
    const mutants = if (plan.get("mutants")) |x| x.items() else none;

    // the baseline: each tour once with no mutant on
    var bases: std.ArrayList(M.BaseRow) = .empty;
    var specs: std.ArrayList(R.TourSpec) = .empty;
    // the order a mutant's tours are walked in is the plan's, from the logbook's wall times, never this run's clock:
    // ordered by the baseline, 10 of 39 kills on stzlib named another first tour from one run to the next (2026-11-29)
    var order: std.ArrayList(Order) = .empty;
    const off = [_]W.Env{.{ .key = M.on_var, .value = "0" }};
    var t0 = std.time.milliTimestamp();
    for (tours, 0..) |t, k| {
        const file = if (t.get("file")) |x| x.str_() else "";
        const was = if (t.get("verdict")) |x| x.str_() else "";
        var spec = try R.haroTour(a, std.fs.path.dirname(file) orelse ".", std.fs.path.basename(file), haro);
        spec.env = &off;
        const w = try R.walkOnceSaid(a, spec, seed, timeout, start, null);
        const now = try R.signature(a, w.tour);
        const steady = spec.readable and eq(now, was);
        try bases.append(a, .{ .file = file, .steady = steady, .was = was, .now = now, .wall_ms = w.tour.run.wall_ms });
        try specs.append(a, spec);
        try order.append(a, .{ .ms = if (t.get("wall_ms")) |x| x.num_() else 0, .file = file });
        sayErr(try std.fmt.allocPrint(a, "testoor mutate: baseline {d}/{d} {s}: {s} ({d} s)" ++ "\n", .{ k + 1, tours.len, file, if (steady) "steady" else "UNSTEADY", @divTrunc(std.time.milliTimestamp() - t0, 1000) }));
        t0 = std.time.milliTimestamp();
    }

    var judged: std.ArrayList(M.Judged) = .empty;
    const log_dir = std.process.getEnvVarOwned(a, "TEMP") catch std.process.getEnvVarOwned(a, "TMPDIR") catch try a.dupe(u8, "/tmp");
    for (mutants, 0..) |m, mi| {
        const k: i64 = if (m.get("k")) |x| x.int_() else 0;
        const ks = try std.fmt.allocPrint(a, "{d}", .{k});
        // the steady tours that ran its function, fastest in the logbook first, then by name
        var mine: std.ArrayList(usize) = .empty;
        if (m.get("tours")) |tv| for (tv.items()) |f| {
            for (bases.items, 0..) |bs, j| {
                if (eq(bs.file, f.str_()) and bs.steady) try mine.append(a, j);
            }
        };
        std.mem.sort(usize, mine.items, order.items, struct {
            fn lt(os: []const Order, x: usize, y: usize) bool {
                if (os[x].ms != os[y].ms) return os[x].ms < os[y].ms;
                return std.mem.lessThan(u8, os[x].file, os[y].file);
            }
        }.lt);
        var walks: std.ArrayList(M.Walk) = .empty;
        const m0 = std.time.milliTimestamp();
        for (mine.items) |j| {
            const bs = bases.items[j];
            const log_path = try std.fmt.allocPrint(a, "{s}/testoor-mutant-{x}-{d}.txt", .{ log_dir, std.crypto.random.int(u64), k });
            const env = [_]W.Env{ .{ .key = M.on_var, .value = ks }, .{ .key = M.log_var, .value = log_path } };
            var spec = specs.items[j];
            spec.env = &env;
            // a mutant that makes a tour loop is held to three times the tour's own walk, and half a minute, from its start
            // as well as from its first output: StzLeft's mutant on stzlib ran one tour 144 s before it printed, against a
            // walk of 0.9 s, when only the deadline after the first output was held (2026-11-29)
            const deadline = @min(timeout, 3 * bs.wall_ms + 30_000);
            const w = try R.walkOnceSaid(a, spec, seed, deadline, @min(start, deadline), null);
            const log_text = readText(a, log_path, 1 << 20) catch "";
            std.fs.cwd().deleteFile(log_path) catch {};
            var own = std.ascii.indexOfIgnoreCase(w.stderr, "in function " ++ M.call_name) != null;
            for (w.lines) |ln| {
                if (std.ascii.indexOfIgnoreCase(ln.text, "in function " ++ M.call_name) != null) own = true;
            }
            const now = try R.signature(a, w.tour);
            try walks.append(a, .{ .tour = bs.file, .was = bs.now, .now = now, .log = log_text, .own_error = own });
            if (own or !eq(bs.now, now)) break;
        }
        const v = try M.judge(a, @intCast(k), mine.items.len, walks.items);
        const target = if (m.get("target")) |x| x.str_() else "";
        const line: i64 = if (m.get("line")) |x| x.int_() else 0;
        try judged.append(a, .{ .k = k, .target = target, .file = if (m.get("file")) |x| x.str_() else "", .line = line, .text = if (m.get("text")) |x| x.str_() else "", .walked = walks.items.len, .v = v });
        sayErr(try std.fmt.allocPrint(a, "testoor mutate: mutant {d}/{d} {s} line {d}: {s}{s}{s} ({d} walk(s), {d} s)" ++ "\n", .{ mi + 1, mutants.len, target, line, v.state.name(), if (v.by.len > 0) " by " else "", v.by, walks.items.len, @divTrunc(std.time.milliTimestamp() - m0, 1000) }));
    }

    const record = try M.recordJson(a, if (plan.get("subject")) |x| x.str_() else "", plan_file, bases.items, judged.items);
    if (out.len > 0) {
        std.fs.cwd().writeFile(.{ .sub_path = out, .data = record }) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor mutate: cannot write {s}: {s}" ++ "\n", .{ out, @errorName(e) }));
    } else {
        say(record);
    }
    var steady_n: usize = 0;
    for (bases.items) |bs| {
        if (bs.steady) steady_n += 1;
    }
    const n = M.countsOf(judged.items);
    sayErr(try std.fmt.allocPrint(a, "testoor mutate: {d} mutant(s): {d} killed, {d} survived, {d} inert, {d} unreached, {d} unjudged; {d} of {d} tour(s) steady" ++ "\n", .{ judged.items.len, n[0], n[1], n[2], n[3], n[4], steady_n, bases.items.len }));
}

// ── `testoor gate`: a refinement kept on the evidence of its tours (TESTOOR_PROTOCOL_3.md 6.22) ──

const GateArgs = struct {
    court: []const u8 = "",
    sentence: []const u8 = "",
    refinement: []const u8 = "",
    tours_dir: []const u8 = "",
    suffix: []const u8 = "_narrated.haro",
    graph_file: []const u8 = "",
    points_file: []const u8 = "",
    policy_file: []const u8 = "",
    policy_court: []const u8 = "",
    /// where the walk's own logbook is written, for `testoor explain`; "" writes none
    logbook_file: []const u8 = "",
    haro: []const u8 = "haro",
    seed: ?f64 = null,
    timeout_ms: f64 = 600_000,
    start_ms: f64 = 1_200_000,
    /// false when the same refinement is walked again: the court then writes the files it wrote before
    protect: bool = true,
};

/// What an earlier refinement of the same sentence left beside it, set aside while the court writes there again: a
/// refinement that is refused must leave the folder as it found it.
const Aside = struct {
    refined: []const u8 = "",
    inverse: []const u8 = "",
    had_refined: bool = false,
    had_inverse: bool = false,
};

const GateRun = struct {
    record: Gt.Record,
    rows: []const Gt.Row = &.{},
    tours: []const V.Tour = &.{},
    why_incomplete: []const u8 = "",
    /// the walk's logbook, as `testoor walk --json` writes one; "" when the rules refused
    logbook: []const u8 = "",
    aside: Aside = .{},
};

const gate_nocache = [_]W.Env{.{ .key = "HARO_NOCACHE", .value = "1" }};
const gate_aside_suffix = ".kept-before";

fn gateSetAside(a: std.mem.Allocator, sentence: []const u8) !Aside {
    var as = Aside{
        .refined = try std.fmt.allocPrint(a, "{s}.refined", .{sentence}),
        .inverse = try std.fmt.allocPrint(a, "{s}.revert.rfn", .{sentence}),
    };
    const cwd = std.fs.cwd();
    as.had_refined = if (cwd.rename(as.refined, try std.fmt.allocPrint(a, "{s}{s}", .{ as.refined, gate_aside_suffix }))) |_| true else |_| false;
    as.had_inverse = if (cwd.rename(as.inverse, try std.fmt.allocPrint(a, "{s}{s}", .{ as.inverse, gate_aside_suffix }))) |_| true else |_| false;
    return as;
}

/// what the court wrote is removed, and what stood there before is back
fn gatePutBack(a: std.mem.Allocator, as: Aside) void {
    if (as.refined.len == 0) return;
    const cwd = std.fs.cwd();
    cwd.deleteFile(as.refined) catch {};
    cwd.deleteFile(as.inverse) catch {};
    if (as.had_refined) cwd.rename(std.fmt.allocPrint(a, "{s}{s}", .{ as.refined, gate_aside_suffix }) catch return, as.refined) catch {};
    if (as.had_inverse) cwd.rename(std.fmt.allocPrint(a, "{s}{s}", .{ as.inverse, gate_aside_suffix }) catch return, as.inverse) catch {};
}

/// the refinement is kept: what stood there before is let go
fn gateLetGo(a: std.mem.Allocator, as: Aside) void {
    if (as.refined.len == 0) return;
    const cwd = std.fs.cwd();
    if (as.had_refined) cwd.deleteFile(std.fmt.allocPrint(a, "{s}{s}", .{ as.refined, gate_aside_suffix }) catch return) catch {};
    if (as.had_inverse) cwd.deleteFile(std.fmt.allocPrint(a, "{s}{s}", .{ as.inverse, gate_aside_suffix }) catch return) catch {};
}

/// a court's answer on its standard output, run from the current folder as Haro's guard runs a court
fn courtSays(a: std.mem.Allocator, ga: GateArgs, court: []const u8, tail: []const []const u8) ![]const []const u8 {
    var argv: std.ArrayList([]const u8) = .empty;
    try argv.appendSlice(a, &.{ ga.haro, court });
    try argv.appendSlice(a, tail);
    const w = W.walk(a, .{ .argv = argv.items, .cwd = null, .env = &gate_nocache, .timeout_ms = 120_000 }) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor gate: cannot run {s} {s} ({s})" ++ "\n", .{ ga.haro, court, @errorName(e) }));
    if (w.hung) fail(try std.fmt.allocPrint(a, "testoor gate: {s} did not answer before its deadline" ++ "\n", .{court}));
    var out: std.ArrayList([]const u8) = .empty;
    for (w.lines) |l| try out.append(a, l.text);
    if (out.items.len == 0) fail(try std.fmt.allocPrint(a, "testoor gate: {s} printed nothing: {s}" ++ "\n", .{ court, T.trimSp(w.stderr) }));
    return out.items;
}

fn gateReadPolicy(a: std.mem.Allocator, ga: GateArgs) !Gt.Policy {
    if (ga.policy_file.len == 0) return .{};
    if (ga.policy_court.len == 0) fail("testoor gate: --policy names a sentence, and --policy-court the court that judges it" ++ "\n");
    const lines = try courtSays(a, ga, ga.policy_court, &.{ "check", ga.policy_file });
    var all = T.Buf.init(a);
    for (lines) |l| {
        try all.s(l);
        try all.c('\n');
    }
    return Gt.readPolicy(a, try all.done()) catch |e| switch (e) {
        error.NotAccepted => fail(try std.fmt.allocPrint(a, "testoor gate: {s} does not accept the policy {s}: {s}" ++ "\n", .{ ga.policy_court, ga.policy_file, lines[0] })),
        else => fail(try std.fmt.allocPrint(a, "testoor gate: {s} is not a policy: its court prints no agent_from_tier and trusted_unjudged" ++ "\n", .{ga.policy_file})),
    };
}

/// One refinement through the rules and, when they admit it, through its tours. Everything the gate reads is read
/// before the court is asked, so a file that is missing stops the gate before anything is written. Nothing is decided
/// to stay here: what the court wrote is left for the caller to keep (`gateLetGo`) or to remove (`gatePutBack`).
fn gateOnce(a: std.mem.Allocator, ga: GateArgs, refinement: []const u8, policy: Gt.Policy, judge: bool) !GateRun {
    const rfn_text = readText(a, refinement, 16 * 1024 * 1024) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor gate: cannot read the refinement {s} ({s})" ++ "\n", .{ refinement, @errorName(e) }));
    const stated = try Gt.readRefinement(a, rfn_text);
    var rec = Gt.Record{
        .verdict = "refused",
        .court = ga.court,
        .sentence = ga.sentence,
        .refinement = refinement,
        .stated = stated,
        .admitted = false,
        .graph = ga.graph_file,
        .points = ga.points_file,
        .folder = ga.tours_dir,
        .policy = policy,
        .policy_from = ga.policy_file,
        .policy_court = ga.policy_court,
    };
    const points = Gt.readPoints(a, try readJsonFile(a, "gate", ga.points_file)) catch
        fail(try std.fmt.allocPrint(a, "testoor gate: {s} is not a points file: a points list, each with a seat" ++ "\n", .{ga.points_file}));
    const graph_text = readText(a, ga.graph_file, 1 << 30) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor gate: cannot read the graph {s} ({s})" ++ "\n", .{ ga.graph_file, @errorName(e) }));
    const g_rec = try readGraphFile(a, "gate", ga.graph_file);
    const found = R.discover(a, ga.tours_dir, ga.suffix) catch |e|
        fail(try std.fmt.allocPrint(a, "testoor gate: no such folder of tours: {s} ({s})" ++ "\n", .{ ga.tours_dir, @errorName(e) }));
    if (stated.target.len > 0 and Gt.pointOf(points, stated.target) == null)
        fail(try std.fmt.allocPrint(a, "testoor gate: {s} names no point for {s}: the gate cannot tell which functions read it, and asks the court nothing" ++ "\n", .{ ga.points_file, stated.target }));

    const aside: Aside = if (ga.protect) try gateSetAside(a, ga.sentence) else .{};
    const lines = try courtSays(a, ga, ga.court, &.{ "refine", ga.sentence, refinement });
    const ad = Gt.parseAdmitted(lines[0]) orelse {
        rec.stage = "rules";
        rec.words = lines[0];
        rec.code = if (lines.len > 1) Gt.refusalCode(a, lines[1]) else "";
        rec.why = "the rules of the language refuse it";
        return .{ .record = rec, .aside = aside };
    };
    rec.admitted = true;
    rec.stages = ad.stages;
    rec.stated.posture = ad.posture;
    rec.refined = try std.fmt.allocPrint(a, "{s}.refined", .{ga.sentence});
    rec.inverse = ad.inverse;

    // the cascade: the functions that read the value, and their callers in the program's graph
    const point = Gt.pointOf(points, ad.target) orelse {
        std.fs.cwd().deleteFile(rec.refined) catch {};
        std.fs.cwd().deleteFile(rec.inverse) catch {};
        gatePutBack(a, aside);
        fail(try std.fmt.allocPrint(a, "testoor gate: {s} names no point for {s}: what the court wrote is removed" ++ "\n", .{ ga.points_file, ad.target }));
    };
    rec.point = point;
    var b = T.Buf.init(a);
    try b.s("{\"protocol\":3,\"graph\":");
    try b.s(graph_text);
    try b.s(",\"changed\":[");
    for (point.read_by, 0..) |c, k| {
        if (k > 0) try b.c(',');
        try b.js(c);
    }
    try b.s("],\"tours\":[");
    var n_tours: usize = 0;
    for (found) |rel| {
        const src = readText(a, try std.fs.path.join(a, &.{ ga.tours_dir, rel }), 64 * 1024 * 1024) catch continue;
        if (n_tours > 0) try b.c(',');
        n_tours += 1;
        try b.s("{\"file\":");
        try b.js(rel);
        try b.s(",\"names\":[");
        for (try Rd.namesOf(a, src), 0..) |nm, k| {
            if (k > 0) try b.c(',');
            try b.js(nm);
        }
        try b.s("]}");
    }
    try b.s("]}");
    const impact_text = A.impactJson(a, try b.done()) catch |e| {
        gatePutBack(a, aside);
        fail(try std.fmt.allocPrint(a, "testoor gate: {s} is not a graph record ({s}); what the court wrote is removed" ++ "\n", .{ ga.graph_file, @errorName(e) }));
    };
    const idoc = try J.parse(a, impact_text);
    var cascade: std.ArrayList([]const u8) = .empty;
    if (idoc.get("reach")) |rv| for (rv.items()) |x| try cascade.append(a, x.str_());
    var walked: std.ArrayList([]const u8) = .empty;
    if (idoc.get("selected")) |sv| for (sv.items()) |x| try walked.append(a, x.str_());
    var left: std.ArrayList([]const u8) = .empty;
    if (idoc.get("skipped")) |sv| for (sv.items()) |x| try left.append(a, x.str_());
    rec.cascade = cascade.items;
    rec.walked = walked.items;
    rec.left_out = left.items;
    rec.complete = if (idoc.get("complete")) |x| x.truthy() else true;
    const why_incomplete: []const u8 = if (idoc.get("why")) |x| x.str_() else "";

    // the walk: each tour reads the sentence as the refinement leaves it, by the path in TESTOOR_SUBJECT
    const subject = try slashes(a, std.fs.cwd().realpathAlloc(a, rec.refined) catch |e| {
        gatePutBack(a, aside);
        fail(try std.fmt.allocPrint(a, "testoor gate: the court admitted the refinement and {s} is not there ({s})" ++ "\n", .{ rec.refined, @errorName(e) }));
    });
    const env = try a.alloc(W.Env, 1);
    env[0] = .{ .key = "TESTOOR_SUBJECT", .value = subject };
    var specs = try a.alloc(R.TourSpec, walked.items.len);
    for (walked.items, 0..) |rel, k| {
        specs[k] = try R.haroTour(a, ga.tours_dir, rel, ga.haro);
        specs[k].env = env;
    }
    var st = L.Settings{ .by = "testoor gate", .root = ga.tours_dir, .timeout_ms = ga.timeout_ms, .start_ms = ga.start_ms };
    if (ga.seed) |s| st.seed = s;
    // against the program's graph: a tour walked in a probed copy says which functions it ran (`testoor explain` reads them)
    st.graph = .{ .complete = g_rec.complete, .why = g_rec.why, .owned = @intCast(G.functionCount(g_rec)) };
    const res = try R.run(a, .{ .settings = st, .tours = specs, .graph = g_rec }, null);
    var lb = T.Buf.init(a);
    try L.runJson(&lb, res.settings, res.tours);
    try lb.c('\n');
    rec.seed = res.settings.seed;
    rec.counts = Gt.countsOf(res.tours);
    rec.claims = try Gt.rowsOf(a, res.tours);
    if (judge) {
        const d = try Gt.decide(a, policy, ad.posture, point.tier, rec.counts);
        rec.verdict = if (d.kept) "kept" else "refused";
        rec.stage = if (d.kept) "" else "evidence";
        rec.why = d.why;
    } else {
        rec.verdict = "walked";
    }
    return .{ .record = rec, .rows = rec.claims, .tours = res.tours, .why_incomplete = why_incomplete, .logbook = try lb.done(), .aside = aside };
}

fn joinNames(a: std.mem.Allocator, xs: []const []const u8) ![]const u8 {
    if (xs.len == 0) return "none";
    return std.mem.join(a, ", ", xs);
}

fn gateCounts(a: std.mem.Allocator, c: Gt.Counts) ![]const u8 {
    const base = try std.fmt.allocPrint(a, "{d} kept, {d} diverged, {d} unreached, {d} unjudged", .{ c.kept, c.diverged, c.unreached, c.unjudged });
    if (c.unperceived == 0) return base;
    return std.fmt.allocPrint(a, "{s}, {d} unperceived", .{ base, c.unperceived });
}

fn sayf(a: std.mem.Allocator, comptime fmt: []const u8, args: anytype) void {
    say(std.fmt.allocPrint(a, fmt ++ "\n", args) catch return);
}

/// what was proposed, and what the rules said of it
fn gateHead(a: std.mem.Allocator, r: Gt.Record) void {
    sayf(a, "testoor gate: {s} {s} -> {s}, proposed by {s} [{s}]", .{ r.stated.target, r.stated.from, r.stated.to, r.stated.author, r.stated.posture });
    if (r.admitted) {
        sayf(a, "  rules     admitted by {s}: {s}", .{ r.court, r.stages });
    } else {
        sayf(a, "  rules     refused by {s}{s}{s}: {s}", .{ r.court, if (r.code.len > 0) " as " else "", r.code, r.words });
    }
}

/// the cascade and the tours it selects
fn gateCascade(a: std.mem.Allocator, g: GateRun) !void {
    const r = g.record;
    const p = r.point orelse return;
    sayf(a, "  cascade   {s} is read by {s}; the change reaches {s}", .{ p.seat, try joinNames(a, p.read_by), try joinNames(a, r.cascade) });
    const total = r.walked.len + r.left_out.len;
    if (r.complete) {
        sayf(a, "  tours     {d} of {d} concern it: {s}; left out: {s}", .{ r.walked.len, total, try joinNames(a, r.walked), try joinNames(a, r.left_out) });
    } else {
        sayf(a, "  tours     {d} of {d}, every tour: the graph is not complete ({s})", .{ r.walked.len, total, g.why_incomplete });
    }
}

/// the claims that are not kept, each with its tour and its step
fn gateNotKept(a: std.mem.Allocator, rows: []const Gt.Row) void {
    for (rows) |c| {
        if (eq(c.state, "kept")) continue;
        sayf(a, "      {s}  {s}: {s}: {s}", .{ c.state, c.tour, c.stop, c.claim });
    }
}

fn gateLeave(code: u8) noreturn {
    sayf(g_a, "exit {d}", .{code});
    if (builtin.os.tag == .windows and W.leaked_readers.load(.acquire) > 0) {
        _ = std.os.windows.kernel32.TerminateProcess(std.os.windows.GetCurrentProcess(), code);
    }
    std.process.exit(code);
}

fn gateCmd(a: std.mem.Allocator, args: []const []const u8) !void {
    var ga = GateArgs{ .haro = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro" };
    var options: std.ArrayList([]const u8) = .empty;
    var out_file: []const u8 = "";
    var again: []const u8 = "";
    var positional: std.ArrayList([]const u8) = .empty;
    var i: usize = 2;
    while (i < args.len) : (i += 1) {
        if (!T.startsWith(args[i], "--")) {
            try positional.append(a, args[i]);
            continue;
        }
        if (i + 1 >= args.len) usage();
        const v = args[i + 1];
        if (eq(args[i], "--tours")) {
            ga.tours_dir = v;
        } else if (eq(args[i], "--suffix")) {
            ga.suffix = v;
        } else if (eq(args[i], "--graph")) {
            ga.graph_file = v;
        } else if (eq(args[i], "--points")) {
            ga.points_file = v;
        } else if (eq(args[i], "--policy")) {
            ga.policy_file = v;
        } else if (eq(args[i], "--policy-court")) {
            ga.policy_court = v;
        } else if (eq(args[i], "--logbook")) {
            ga.logbook_file = v;
        } else if (eq(args[i], "--option")) {
            try options.append(a, v);
        } else if (eq(args[i], "--haro")) {
            ga.haro = v;
        } else if (eq(args[i], "--out")) {
            out_file = v;
        } else if (eq(args[i], "--again")) {
            again = v;
        } else if (eq(args[i], "--seed")) {
            ga.seed = T.parseNumber(v) orelse fail("testoor gate: a number is wanted after --seed" ++ "\n");
        } else if (eq(args[i], "--timeout")) {
            ga.timeout_ms = @floatFromInt(parseCount(a, "--timeout", v));
        } else if (eq(args[i], "--start")) {
            ga.start_ms = @floatFromInt(parseCount(a, "--start", v));
        } else usage();
        i += 1;
    }

    // the same walk made again, from a kept refinement's record
    var before: []const Gt.Row = &.{};
    if (again.len > 0) {
        if (positional.items.len != 0) usage();
        const doc = try readJsonFile(a, "gate", again);
        const s = struct {
            fn of(d: J.Value, key: []const u8) []const u8 {
                return if (d.get(key)) |x| x.str_() else "";
            }
        };
        if (!eq(s.of(doc, "testoor"), "gate") or doc.get("claims") == null)
            fail(try std.fmt.allocPrint(a, "testoor gate: {s} is not the record of a refinement that reached its tours" ++ "\n", .{again}));
        ga.court = s.of(doc, "court");
        ga.sentence = s.of(doc, "sentence");
        ga.refinement = s.of(doc, "refinement");
        ga.graph_file = s.of(doc, "graph");
        ga.points_file = s.of(doc, "points");
        if (doc.get("tours")) |t| ga.tours_dir = s.of(t, "folder");
        if (doc.get("policy")) |p| {
            ga.policy_file = s.of(p, "from");
            ga.policy_court = s.of(p, "court");
        }
        ga.seed = if (doc.get("seed")) |x| x.num_() else null;
        ga.protect = false;
        before = try Gt.rowsOfRecord(a, doc);
    } else {
        if (positional.items.len != 3) usage();
        ga.court = positional.items[0];
        ga.sentence = positional.items[1];
        ga.refinement = positional.items[2];
    }
    if (ga.tours_dir.len == 0 or ga.graph_file.len == 0 or ga.points_file.len == 0)
        fail("testoor gate: the gate needs --tours FOLDER, --graph GRAPH.json and --points POINTS.json" ++ "\n");
    const policy = try gateReadPolicy(a, ga);

    if (again.len > 0) {
        const g = try gateOnce(a, ga, ga.refinement, policy, true);
        gateHead(a, g.record);
        if (!g.record.admitted) {
            say("DIFFERS     the rules refuse today the refinement that the record holds as kept\n");
            gateLeave(1);
        }
        try gateCascade(a, g);
        sayf(a, "  evidence  {s}  seed {s}", .{ try gateCounts(a, g.record.counts), try T.fmtNum(a, g.record.seed) });
        const d = try Gt.differing(a, before, g.rows);
        for (d) |x| sayf(a, "      {s}: {s}: {s}  {s} in the record, {s} now", .{ x.tour, x.stop, x.claim, x.first, x.other });
        if (d.len == 0) {
            sayf(a, "THE SAME    {d} claim(s), each in the state that {s} holds, with its seed", .{ g.rows.len, again });
            gateLeave(0);
        }
        sayf(a, "DIFFERS     {d} claim(s) are not in the state that {s} holds", .{ d.len, again });
        gateLeave(1);
    }

    if (options.items.len > 0) {
        // several options for one value: the same tours on each, and the first admitted one is what the others are held to
        if (options.items.len < 2) fail("testoor gate: an option is compared with another: give --option twice or more" ++ "\n");
        const rfn_text = readText(a, ga.refinement, 16 * 1024 * 1024) catch |e|
            fail(try std.fmt.allocPrint(a, "testoor gate: cannot read the refinement {s} ({s})" ++ "\n", .{ ga.refinement, @errorName(e) }));
        const base = std.process.getEnvVarOwned(a, "TEMP") catch std.process.getEnvVarOwned(a, "TMPDIR") catch try a.dupe(u8, "/tmp");
        const dir = try std.fmt.allocPrint(a, "{s}{c}testoor-gate-{x}", .{ base, std.fs.path.sep, std.crypto.random.int(u64) });
        try std.fs.cwd().makePath(dir);
        defer std.fs.cwd().deleteTree(dir) catch {};
        var first: ?[]const Gt.Row = null;
        var first_at: usize = 0;
        var differ: usize = 0;
        var refused: usize = 0;
        var said_head = false;
        var seed = ga.seed;
        for (options.items, 0..) |opt, k| {
            const text = (try Gt.withOption(a, rfn_text, opt)) orelse
                fail(try std.fmt.allocPrint(a, "testoor gate: {s} states no TO with a quoted value, or the option holds a quote" ++ "\n", .{ga.refinement}));
            const path = try slashes(a, try std.fmt.allocPrint(a, "{s}{c}option-{d}.rfn", .{ dir, std.fs.path.sep, k + 1 }));
            try std.fs.cwd().writeFile(.{ .sub_path = path, .data = text });
            var ga_k = ga;
            ga_k.seed = seed;
            const g = try gateOnce(a, ga_k, path, policy, false);
            gatePutBack(a, g.aside);
            if (!said_head) {
                sayf(a, "testoor gate: {s}, {d} options, proposed by {s} [{s}]", .{ g.record.stated.target, options.items.len, g.record.stated.author, g.record.stated.posture });
                said_head = true;
            }
            if (!g.record.admitted) {
                refused += 1;
                sayf(a, "  option {d}  \"{s}\"  refused by the rules{s}{s}: {s}", .{ k + 1, opt, if (g.record.code.len > 0) " as " else "", g.record.code, g.record.words });
                continue;
            }
            seed = g.record.seed;
            if (first == null) {
                try gateCascade(a, g);
                first = g.rows;
                first_at = k + 1;
                sayf(a, "  option {d}  \"{s}\"  {s}", .{ k + 1, opt, try gateCounts(a, g.record.counts) });
                continue;
            }
            const d = try Gt.differing(a, first.?, g.rows);
            if (d.len == 0) {
                sayf(a, "  option {d}  \"{s}\"  {s}: the same as option {d}", .{ k + 1, opt, try gateCounts(a, g.record.counts), first_at });
            } else {
                differ += 1;
                sayf(a, "  option {d}  \"{s}\"  {s}: DIFFERS from option {d}", .{ k + 1, opt, try gateCounts(a, g.record.counts), first_at });
                for (d) |x| sayf(a, "      {s}: {s}: {s}  {s} with option {d}, {s} with option {d}", .{ x.tour, x.stop, x.claim, x.first, first_at, x.other, k + 1 });
            }
        }
        const n_claims: usize = if (first) |f| f.len else 0;
        if (first == null) {
            sayf(a, "REFUSED     the rules refuse each of the {d} options, and no tour was run; nothing is kept, {s} is as it was", .{ options.items.len, ga.sentence });
            gateLeave(1);
        }
        if (differ == 0 and refused == 0) {
            sayf(a, "AGREE       the {d} options give the same results on {d} claim(s); nothing is kept, {s} is as it was", .{ options.items.len, n_claims, ga.sentence });
            gateLeave(0);
        }
        const also = if (refused > 0) try std.fmt.allocPrint(a, ", and the rules refuse {d}", .{refused}) else "";
        sayf(a, "DIFFER      {d} of {d} options give other results than option {d}{s}; nothing is kept, {s} is as it was", .{ differ, options.items.len, first_at, also, ga.sentence });
        gateLeave(1);
    }

    const g = try gateOnce(a, ga, ga.refinement, policy, true);
    const r = g.record;
    gateHead(a, r);
    if (!r.admitted) {
        gatePutBack(a, g.aside);
        if (out_file.len > 0) try std.fs.cwd().writeFile(.{ .sub_path = out_file, .data = try Gt.recordJson(a, r) });
        say("REFUSED     by the rules of the language; no tour was run\n");
        gateLeave(1);
    }
    try gateCascade(a, g);
    if (ga.logbook_file.len > 0) try std.fs.cwd().writeFile(.{ .sub_path = ga.logbook_file, .data = g.logbook });
    sayf(a, "  evidence  {s}  seed {s}  ({s} s)", .{ try gateCounts(a, r.counts), try T.fmtNum(a, r.seed), try T.fmtNum(a, @round(r.counts.wall_ms / 10.0) / 100.0) });
    gateNotKept(a, g.rows);
    const p = r.point.?;
    sayf(a, "  policy    {s}: every claim true is asked of a proposal below trusted from tier {d}, a trusted author's claim not judged is {s}; this value's tier is {d}", .{
        if (ga.policy_file.len > 0) ga.policy_file else "the default",
        policy.agent_from_tier,
        if (policy.trusted_unjudged) "allowed" else "refused",
        p.tier,
    });
    if (eq(r.verdict, "kept")) {
        gateLetGo(a, g.aside);
        const ev = if (out_file.len > 0) out_file else try std.fmt.allocPrint(a, "{s}.evidence.json", .{ga.sentence});
        try std.fs.cwd().writeFile(.{ .sub_path = ev, .data = try Gt.recordJson(a, r) });
        sayf(a, "KEPT        {s}; its inverse in {s}; its evidence in {s}", .{ r.refined, r.inverse, ev });
        gateLeave(0);
    }
    gatePutBack(a, g.aside);
    if (out_file.len > 0) try std.fs.cwd().writeFile(.{ .sub_path = out_file, .data = try Gt.recordJson(a, r) });
    sayf(a, "REFUSED     at the stage of evidence: {s}; what the court wrote for it is removed{s}", .{
        r.why,
        if (g.aside.had_refined) try std.fmt.allocPrint(a, ", and {s} is the one kept before", .{r.refined}) else "",
    });
    gateLeave(1);
}

pub fn main() !void {
    var arena = std.heap.ArenaAllocator.init(std.heap.page_allocator);
    defer arena.deinit();
    const a = arena.allocator();
    g_a = a;
    g_out = std.fs.File.stdout();
    const args = try std.process.argsAlloc(a);
    if (args.len >= 2 and (eq(args[1], "version") or eq(args[1], "--version"))) {
        say(version_line ++ "\n");
        return;
    }
    if (args.len >= 3 and eq(args[1], "graph")) return graph(a, args);
    if (args.len >= 3 and eq(args[1], "impact")) return impact(a, args);
    if (args.len >= 3 and eq(args[1], "probe")) return probe(a, args);
    if (args.len >= 3 and eq(args[1], "mutants")) return mutantsCmd(a, args);
    if (args.len >= 3 and eq(args[1], "mutate")) return mutateCmd(a, args);
    if (args.len >= 3 and eq(args[1], "excursions")) return excursionsCmd(a, args);
    if (args.len >= 3 and eq(args[1], "perceptions")) return perceptionsCmd(a, args);
    if (args.len >= 3 and eq(args[1], "perceive")) return perceiveCmd(a, args);
    if (args.len >= 3 and eq(args[1], "inherit")) return inheritCmd(a, args);
    if (args.len >= 3 and eq(args[1], "inherited")) return inheritedCmd(a, args);
    if (args.len >= 3 and eq(args[1], "explain")) return explainCmd(a, args);
    if (args.len >= 3 and eq(args[1], "incidents")) return incidentsCmd(a, args);
    if (args.len >= 3 and eq(args[1], "map")) return mapCmd(a, args);
    if (args.len >= 3 and eq(args[1], "invariants")) return invariantsCmd(a, args);
    if (args.len >= 3 and eq(args[1], "bind")) return bindCmd(a, args);
    if (args.len >= 3 and eq(args[1], "draft")) return draftCmd(a, args);
    if (args.len >= 3 and eq(args[1], "exhaust")) return exhaustCmd(a, args);
    if (args.len >= 3 and eq(args[1], "property")) return propertyCmd(a, args);
    if (args.len >= 3 and eq(args[1], "golden")) return goldenCmd(a, args);
    if (args.len >= 3 and eq(args[1], "cases")) return casesCmd(a, args);
    if (args.len >= 3 and eq(args[1], "gate")) return gateCmd(a, args);
    if (args.len >= 3 and eq(args[1], "varies")) return variesCmd(a, args);
    if (args.len >= 3 and eq(args[1], "recall")) return recallCmd(a, args);
    if (args.len >= 3 and eq(args[1], "report")) return report(a, args);
    if (args.len < 3 or (!eq(args[1], "run") and !eq(args[1], "walk"))) usage();
    const walking = eq(args[1], "walk");
    var suffix: []const u8 = "_narrated.haro";
    var haro: []const u8 = std.process.getEnvVarOwned(a, "HARO_EXE") catch "haro";

    var mode: Mode = .auto;
    var seed: ?f64 = null;
    var repeat: ?f64 = null;
    var timeout: ?f64 = null;
    var start: ?f64 = null;
    var ladder = false;
    var cases_mode = false;
    var twin: []const u8 = "";
    var graph_file: []const u8 = "";
    var impact_file: []const u8 = "";
    var perceptions_file: []const u8 = "";
    var i: usize = 3;
    while (i < args.len) : (i += 1) {
        if (eq(args[i], "--ladder")) {
            ladder = true;
        } else if (eq(args[i], "--impact") and i + 1 < args.len) {
            impact_file = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--values")) {
            L.write_values = true;
        } else if (eq(args[i], "--perceptions") and i + 1 < args.len) {
            perceptions_file = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--graph") and i + 1 < args.len) {
            graph_file = args[i + 1];
            i += 1;
        } else if (walking and eq(args[i], "--suffix") and i + 1 < args.len) {
            suffix = args[i + 1];
            i += 1;
        } else if (walking and eq(args[i], "--haro") and i + 1 < args.len) {
            haro = args[i + 1];
            i += 1;
        } else if (walking and eq(args[i], "--cases")) {
            cases_mode = true;
        } else if (walking and eq(args[i], "--twin") and i + 1 < args.len) {
            twin = args[i + 1];
            i += 1;
        } else if (eq(args[i], "--json")) {
            mode = .json;
        } else if (eq(args[i], "--prose")) {
            mode = .prose;
        } else if ((eq(args[i], "--seed") or eq(args[i], "--repeat") or eq(args[i], "--timeout") or eq(args[i], "--start")) and i + 1 < args.len) {
            const v = T.parseNumber(args[i + 1]) orelse refuse(a, mode, "a number is wanted after the flag");
            if (eq(args[i], "--seed")) seed = v else if (eq(args[i], "--repeat")) repeat = v else if (eq(args[i], "--start")) start = v else timeout = v;
            i += 1;
        } else {
            usage();
        }
    }

    var m: R.Manifest = undefined;
    if (walking) {
        // P3.6: the tours under a folder, read by the Haro face -- no manifest, no other language
        if (cases_mode and eq(suffix, "_narrated.haro")) suffix = "court_cases.json";
        const found = R.discover(a, args[2], suffix) catch |e|
            refuse(a, mode, try std.fmt.allocPrint(a, "no such root: {s} ({s})", .{ args[2], @errorName(e) }));
        var specs = try a.alloc(R.TourSpec, found.len);
        if (cases_mode) {
            // TESTOOR_ON_HARO.md rungs 1 and 2: a declared language's case file is a tour this program runs itself
            const self = try std.fs.selfExePathAlloc(a);
            for (found, 0..) |rel, k| {
                const path = try std.fmt.allocPrint(a, "{s}/{s}", .{ std.mem.trimRight(u8, args[2], "/\\"), rel });
                var argv: std.ArrayList([]const u8) = .empty;
                try argv.appendSlice(a, &.{ self, "cases", path, "--haro", haro });
                if (twin.len > 0) try argv.appendSlice(a, &.{ "--twin", twin });
                specs[k] = .{ .file = path, .argv = argv.items, .record = R.selfDescribing(path) };
            }
        } else {
            for (found, 0..) |rel, k| specs[k] = try R.haroTour(a, args[2], rel, haro);
        }
        // a guard's FIRST run on haro.exe after the library changes compiles its image of the library before it prints:
        // measured 5 to 11 minutes a guard on 2026-11-12 (49.5 MB each), 20 s to 182 s on 2026-11-13, then seconds. So
        // 20 minutes to start, and 10 to run once it has printed (TESTOOR-COLD-DEADLINE-01)
        m = .{ .settings = .{ .root = args[2], .timeout_ms = 600_000, .start_ms = 1_200_000 }, .tours = specs };
    } else {
        const text = (if (eq(args[2], "-"))
            std.fs.File.stdin().readToEndAlloc(a, 256 * 1024 * 1024)
        else
            readText(a, args[2], 256 * 1024 * 1024)) catch |e|
            refuse(a, mode, try std.fmt.allocPrint(a, "cannot read the manifest {s}: {s}", .{ args[2], @errorName(e) }));
        const doc = J.parse(a, text) catch refuse(a, mode, "the manifest is not a JSON document");
        m = R.fromValue(a, doc) catch refuse(a, mode, "the manifest is missing a field the runner reads");
    }
    if (seed) |v| m.settings.seed = v;
    if (repeat) |v| m.settings.repeat = v;
    if (timeout) |v| m.settings.timeout_ms = v;
    if (start) |v| m.settings.start_ms = v;
    if (ladder) m.settings.ladder = true;
    if (graph_file.len > 0) {
        const gt = readText(a, graph_file, 1 << 30) catch |e|
            refuse(a, mode, try std.fmt.allocPrint(a, "cannot read the graph {s}: {s}", .{ graph_file, @errorName(e) }));
        const gd = J.parse(a, gt) catch refuse(a, mode, "the graph is not a JSON document");
        const g = G.fromValue(a, gd) catch refuse(a, mode, "the graph is not a graph record");
        m.graph = g;
        m.settings.graph = .{ .complete = g.complete, .why = g.why, .owned = @intCast(G.functionCount(g)) };
    }
    // the set a floor's grade is judged over (section 5.2): the impact record `testoor impact` wrote, given as a file where
    // a manifest would carry it as `run.impact`. The file's record stands in place of the manifest's
    if (impact_file.len > 0) {
        const it = readText(a, impact_file, 1 << 30) catch |e|
            refuse(a, mode, try std.fmt.allocPrint(a, "cannot read the impact record {s}: {s}", .{ impact_file, @errorName(e) }));
        const id = J.parse(a, it) catch refuse(a, mode, "the impact record is not a JSON document");
        if (id.get("reach") == null) refuse(a, mode, "the impact record holds no reach: it is not a record that testoor impact wrote under protocol 3");
        m.settings.impact = Ev.impactFromValue(a, id) catch refuse(a, mode, "the impact record is not an impact record");
    }
    // TR6: the registry each tour's claims marked `[testoor perceive ID]` are judged by
    if (perceptions_file.len > 0) {
        const pt = readText(a, perceptions_file, 64 * 1024 * 1024) catch |e|
            refuse(a, mode, try std.fmt.allocPrint(a, "cannot read the perceptions {s}: {s}", .{ perceptions_file, @errorName(e) }));
        const reg = try a.create(Pc.Registry);
        reg.* = Pc.parse(a, pt) catch refuse(a, mode, "the perceptions are not a registry of perceptions");
        const ts = try a.dupe(R.TourSpec, m.tours);
        for (ts) |*t| t.perceptions = reg;
        m.tours = ts;
    }
    if (m.settings.by.len == 0 or eq(m.settings.by, "shell")) m.settings.by = "testoor";

    const as_json = switch (mode) {
        .json => true,
        .prose => false,
        .auto => !g_out.isTty(),
    };
    const res = try R.run(a, m, if (as_json) null else streamTour);
    try emit(a, as_json, !as_json and res.settings.refusal.len == 0, res.settings, res.tours);
    const code: u8 = @intCast(L.exitCode(res.settings, res.tours));
    // a reader let go (a descendant escaped the job and holds a pipe) can make a normal exit wait on it
    if (builtin.os.tag == .windows and W.leaked_readers.load(.acquire) > 0) {
        _ = std.os.windows.kernel32.TerminateProcess(std.os.windows.GetCurrentProcess(), code);
    }
    std.process.exit(code);
}
