//! stz_logic, tier 2 -- questions with unknowns, answered top-down (stzlib-logic R4, COMPASS-EXTERCODE-01 (b)).
//!
//! A program is facts and rules whose terms may be compound: `append([], L, L).`,
//! `append([H | T], L, [H | R]) :- append(T, L, R).` A question is a conjunction of goals with unknowns --
//! `append(X, Y, [a, b])` -- and every answer is returned in turn, as the values of its unknowns.
//!
//! The search is top-down: a goal is unified with the head of each clause of its predicate (two-way matching of
//! terms, with the occurs check), and the clause's body is solved left to right, backtracking over every choice.
//! EVERY CALL IS TABLED: the answers of a call are kept under its variant (the call with its unknowns numbered),
//! and a call met again while it is being solved reads the answers found so far; the outermost such call repeats
//! its clauses until a whole pass adds no answer anywhere. So a left-recursive rule such as
//! `path(X, Z) :- path(X, Y), edge(Y, Z).` ends, and on a program that is also Datalog the answers are tier 1's.
//!
//! Bounds, declared and checked:
//!   #steps N.  the most resolution steps (a clause head or a kept answer tried against a goal); default 1,000,000
//!   #depth N.  the most goals nested inside one another, and the deepest term an answer may hold; default 2,000
//! The court refuses before anything runs, by name: LOGIC-SYNTAX, LOGIC-ARITY, LOGIC-ARITY-LIMIT,
//! LOGIC-NEGATION-CYCLE, LOGIC-STEPS-UNREADABLE, LOGIC-DEPTH-UNREADABLE. The search refuses while it runs:
//! LOGIC-STEP-BUDGET-EXCEEDED, LOGIC-DEPTH-LIMIT, LOGIC-FLOUNDER (a goal under `not` that holds an unknown),
//! LOGIC-UNBOUND-COMPARISON (an ordering between terms that are not both constants).

const std = @import("std");
const Allocator = std.mem.Allocator;
const logic = @import("logic.zig");

pub const DEFAULT_STEPS: u64 = 1_000_000;
pub const MAX_STEPS: u64 = 1_000_000_000;
pub const DEFAULT_DEPTH: u32 = 2_000;
pub const MAX_DEPTH: u32 = 10_000;
pub const MAX_ARITY: u32 = 32;
pub const MAGIC: u64 = 0x5354_5a51_5259_0001; // "STZQRY"
// the search's own thread. Windows COMMITS a thread's stack size when the thread starts (CreateThread, flags 0), so
// this is the memory one question holds while it runs; MAX_DEPTH nested goals fit in it (measured by the guard)
const STACK_BYTES: usize = 64 * 1024 * 1024;
const NONE: u32 = std.math.maxInt(u32);

pub const Code = enum(u8) {
    none = 0,
    syntax = 1,
    arity = 2,
    arity_limit = 3,
    negation_cycle = 4,
    steps_unreadable = 5,
    depth_unreadable = 6,
    step_budget = 7,
    depth_limit = 8,
    flounder = 9,
    unbound_comparison = 10,
    no_memory = 11,

    pub fn name(c: Code) []const u8 {
        return switch (c) {
            .none => "",
            .syntax => "LOGIC-SYNTAX",
            .arity => "LOGIC-ARITY",
            .arity_limit => "LOGIC-ARITY-LIMIT",
            .negation_cycle => "LOGIC-NEGATION-CYCLE",
            .steps_unreadable => "LOGIC-STEPS-UNREADABLE",
            .depth_unreadable => "LOGIC-DEPTH-UNREADABLE",
            .step_budget => "LOGIC-STEP-BUDGET-EXCEEDED",
            .depth_limit => "LOGIC-DEPTH-LIMIT",
            .flounder => "LOGIC-FLOUNDER",
            .unbound_comparison => "LOGIC-UNBOUND-COMPARISON",
            .no_memory => "LOGIC-NO-MEMORY",
        };
    }
};

const Stop = error{Stop};

// ---------------------------------------------------------------- templates (clauses and kept answers)

const TKind = enum(u8) { v, atom, fun };
/// v: a = variable number; atom: a = symbol; fun: a = symbol, b = arity, c = first argument in `args`
const TCell = struct { kind: TKind, a: u32, b: u32 = 0, c: u32 = 0 };

const Kind = enum(u8) { pos, neg, cmp };
const Op = enum(u8) { lt, gt, le, ge, eq, ne };
const Lit = struct { kind: Kind, op: Op = .eq, t: u32 = NONE, l: u32 = NONE, r: u32 = NONE, line: u32 };

const Clause = struct {
    cells: []TCell,
    args: []u32,
    head: u32,
    body: []Lit,
    nvars: u32,
    var_names: [][]const u8,
    text: []const u8,
    line: u32,
};

const PredKey = struct { sym: u32, arity: u32 };

/// A predicate's clauses, in order, and indexed by their first argument: a call whose first argument is bound tries
/// only the clauses whose first argument has its name (`by_first`) and those whose first argument is an unknown
/// (`open_first`), merged back into their order.
const PredClauses = struct {
    all: std.ArrayListUnmanaged(u32) = .{},
    by_first: std.AutoHashMapUnmanaged(u64, std.ArrayListUnmanaged(u32)) = .{},
    open_first: std.ArrayListUnmanaged(u32) = .{},

    fn deinit(pc: *PredClauses, a: Allocator) void {
        pc.all.deinit(a);
        var it = pc.by_first.valueIterator();
        while (it.next()) |l| l.deinit(a);
        pc.by_first.deinit(a);
        pc.open_first.deinit(a);
    }
};

/// the name of a first argument: an atom's symbol, or a compound term's functor and arity
fn firstKey(kind_is_fun: bool, sym: u32, arity: u32) u64 {
    return if (kind_is_fun) (@as(u64, 1) << 63) | (@as(u64, arity) << 32) | sym else sym;
}

// ---------------------------------------------------------------- the heap (terms while a search runs)

const HKind = enum(u8) { ref, atom, fun };
/// ref: a = the cell it is bound to (itself while unbound); atom: a = symbol; fun: a = symbol, b = arity, c = first argument in `hargs`
const HCell = struct { kind: HKind, a: u32, b: u32 = 0, c: u32 = 0 };

// ---------------------------------------------------------------- tables

const Status = enum(u8) { in_progress, incomplete, complete };
const Answer = struct { root: u32, nvars: u32 };

const Table = struct {
    key: []u8,
    status: Status,
    dfn: u32,
    low: u32,
    pass: u64 = 0,
    listed: bool = false, // on the waiting list
    cells: std.ArrayListUnmanaged(TCell) = .{},
    args: std.ArrayListUnmanaged(u32) = .{},
    answers: std.ArrayListUnmanaged(Answer) = .{},
    seen: std.StringHashMapUnmanaged(void) = .{},

    fn deinit(t: *Table, a: Allocator) void {
        var it = t.seen.keyIterator();
        while (it.next()) |k| a.free(k.*);
        t.seen.deinit(a);
        t.cells.deinit(a);
        t.args.deinit(a);
        t.answers.deinit(a);
        a.free(t.key);
    }
};

// ---------------------------------------------------------------- the database

pub const Db = struct {
    magic: u64 = MAGIC,
    counting: *logic.Counting,
    a: Allocator,
    syms: std.ArrayListUnmanaged([]const u8) = .{},
    nums: std.ArrayListUnmanaged(?f64) = .{},
    symmap: std.StringHashMapUnmanaged(u32) = .{},
    clauses: std.ArrayListUnmanaged(Clause) = .{},
    preds: std.AutoHashMapUnmanaged(PredKey, PredClauses) = .{},
    arity_of: std.AutoHashMapUnmanaged(u32, struct { arity: u32, line: u32 }) = .{}, // predicate symbol -> its one arity

    steps: u64 = DEFAULT_STEPS,
    steps_declared: bool = false,
    depth: u32 = DEFAULT_DEPTH,
    depth_declared: bool = false,

    code: Code = .none,
    msg: std.ArrayListUnmanaged(u8) = .{},

    // the last question
    q_vars: std.ArrayListUnmanaged([]const u8) = .{},
    results: std.ArrayListUnmanaged(std.ArrayListUnmanaged([]u8)) = .{}, // per answer, per unknown: its value as text
    steps_used: u64 = 0,
    depth_used: u32 = 0,
    tables_used: u32 = 0,
    ask_ns: u64 = 0,

    // the search
    heap: std.ArrayListUnmanaged(HCell) = .{},
    hargs: std.ArrayListUnmanaged(u32) = .{},
    trail: std.ArrayListUnmanaged(u32) = .{},
    tables: std.StringHashMapUnmanaged(*Table) = .{},
    stack: std.ArrayListUnmanaged(*Table) = .{}, // tables being solved, outermost first
    waiting: std.ArrayListUnmanaged(*Table) = .{}, // incomplete tables: complete when the table they wait on does
    next_dfn: u32 = 0,
    pass: u64 = 0, // passes of leading tables: an incomplete table is solved again once per pass
    answers_total: u64 = 0,
    keybuf: std.ArrayListUnmanaged(u8) = .{},
    result_seen: std.StringHashMapUnmanaged(void) = .{},

    pub fn create(child: Allocator) !*Db {
        const c = try child.create(logic.Counting);
        c.* = .{ .child = child };
        const a = c.allocator();
        const d = try a.create(Db);
        d.* = .{ .counting = c, .a = a };
        return d;
    }

    pub fn destroy(d: *Db) void {
        const a = d.a;
        const c = d.counting;
        d.clearSearch();
        d.tables.deinit(a);
        d.stack.deinit(a);
        d.waiting.deinit(a);
        d.heap.deinit(a);
        d.hargs.deinit(a);
        d.trail.deinit(a);
        d.keybuf.deinit(a);
        d.clearResults();
        d.result_seen.deinit(a);
        d.results.deinit(a);
        d.q_vars.deinit(a);
        for (d.clauses.items) |cl| freeClause(a, cl);
        d.clauses.deinit(a);
        var it = d.preds.valueIterator();
        while (it.next()) |pc| pc.deinit(a);
        d.preds.deinit(a);
        d.arity_of.deinit(a);
        for (d.syms.items) |s| a.free(s);
        d.syms.deinit(a);
        d.nums.deinit(a);
        d.symmap.deinit(a);
        d.msg.deinit(a);
        d.magic = 0;
        a.destroy(d);
        c.child.destroy(c);
    }

    fn clearSearch(d: *Db) void {
        var it = d.tables.valueIterator();
        while (it.next()) |t| {
            t.*.deinit(d.a);
            d.a.destroy(t.*);
        }
        d.tables.clearRetainingCapacity();
        d.stack.clearRetainingCapacity();
        d.waiting.clearRetainingCapacity();
        d.heap.clearRetainingCapacity();
        d.hargs.clearRetainingCapacity();
        d.trail.clearRetainingCapacity();
        d.next_dfn = 0;
        d.pass = 0;
        d.answers_total = 0;
    }

    fn clearResults(d: *Db) void {
        for (d.results.items) |*r| {
            for (r.items) |s| d.a.free(s);
            r.deinit(d.a);
        }
        d.results.clearRetainingCapacity();
        for (d.q_vars.items) |s| d.a.free(s);
        d.q_vars.clearRetainingCapacity();
        var it = d.result_seen.keyIterator();
        while (it.next()) |k| d.a.free(k.*);
        d.result_seen.clearRetainingCapacity();
    }

    pub fn fail(d: *Db, code: Code, line: u32, comptime fmt: []const u8, args: anytype) Code {
        d.code = code;
        d.msg.clearRetainingCapacity();
        const w = d.msg.writer(d.a);
        w.print("{s}", .{code.name()}) catch {};
        if (line > 0) w.print(" line {d}", .{line}) catch {};
        w.print(": ", .{}) catch {};
        w.print(fmt, args) catch {};
        return code;
    }

    pub fn errorText(d: *const Db) []const u8 {
        return d.msg.items;
    }

    pub fn intern(d: *Db, s: []const u8) !u32 {
        if (d.symmap.get(s)) |id| return id;
        const own = try d.a.dupe(u8, s);
        errdefer d.a.free(own);
        const id: u32 = @intCast(d.syms.items.len);
        try d.syms.append(d.a, own);
        try d.nums.append(d.a, logic.parseNum(own));
        try d.symmap.put(d.a, own, id);
        return id;
    }

    // ---- loading: parse, judge, keep

    pub fn load(d: *Db, text: []const u8) Code {
        d.code = .none;
        var out = Parsed{};
        defer out.deinit(d.a);
        var ps = Parser{ .d = d, .src = text, .out = &out };
        if (ps.program()) |c| return c;
        if (d.judge(&out)) |c| return c;
        d.commit(&out) catch return d.fail(.no_memory, 0, "out of memory while loading", .{});
        return .none;
    }

    pub fn check(d: *Db, text: []const u8) Code {
        d.code = .none;
        var out = Parsed{};
        defer out.deinit(d.a);
        var ps = Parser{ .d = d, .src = text, .out = &out };
        if (ps.program()) |c| return c;
        if (d.judge(&out)) |c| return c;
        return .none;
    }

    pub fn setSteps(d: *Db, n: f64) Code {
        if (!(n >= 1) or n > @as(f64, @floatFromInt(MAX_STEPS)) or @floor(n) != n)
            return d.fail(.steps_unreadable, 0, "the step budget must be a whole number from 1 to {d}", .{MAX_STEPS});
        d.steps = @intFromFloat(n);
        d.steps_declared = true;
        d.code = .none;
        return .none;
    }

    pub fn setDepth(d: *Db, n: f64) Code {
        if (!(n >= 1) or n > @as(f64, @floatFromInt(MAX_DEPTH)) or @floor(n) != n)
            return d.fail(.depth_unreadable, 0, "the depth limit must be a whole number from 1 to {d}", .{MAX_DEPTH});
        d.depth = @intFromFloat(n);
        d.depth_declared = true;
        d.code = .none;
        return .none;
    }

    fn predOf(cl: *const Clause, cell: u32) PredKey {
        const c = cl.cells[cell];
        return if (c.kind == .fun) .{ .sym = c.a, .arity = c.b } else .{ .sym = c.a, .arity = 0 };
    }

    fn judge(d: *Db, out: *Parsed) ?Code {
        if (out.steps_line > 0 and out.steps_bad) return d.fail(.steps_unreadable, out.steps_line, "#steps must be followed by a whole number from 1 to {d}", .{MAX_STEPS});
        if (out.depth_line > 0 and out.depth_bad) return d.fail(.depth_unreadable, out.depth_line, "#depth must be followed by a whole number from 1 to {d}", .{MAX_DEPTH});
        // one arity per predicate, against what is loaded and within the new text
        var seen = std.AutoHashMapUnmanaged(u32, struct { arity: u32, line: u32 }){};
        defer seen.deinit(d.a);
        var it = d.arity_of.iterator();
        while (it.next()) |e| seen.put(d.a, e.key_ptr.*, .{ .arity = e.value_ptr.arity, .line = e.value_ptr.line }) catch return d.fail(.no_memory, 0, "out of memory", .{});
        for (out.clauses.items) |*cl| {
            var uses = std.ArrayListUnmanaged(struct { k: PredKey, line: u32 }){};
            defer uses.deinit(d.a);
            uses.append(d.a, .{ .k = predOf(cl, cl.head), .line = cl.line }) catch return d.fail(.no_memory, 0, "out of memory", .{});
            for (cl.body) |l| if (l.kind != .cmp) {
                uses.append(d.a, .{ .k = predOf(cl, l.t), .line = l.line }) catch return d.fail(.no_memory, 0, "out of memory", .{});
            };
            for (uses.items) |u| {
                if (u.k.arity > MAX_ARITY) return d.fail(.arity_limit, u.line, "{s} has {d} arguments; the limit is {d}", .{ d.syms.items[u.k.sym], u.k.arity, MAX_ARITY });
                if (seen.get(u.k.sym)) |have| {
                    if (have.arity != u.k.arity)
                        return d.fail(.arity, u.line, "{s} is used with {d} argument{s} at line {d}, and with {d} here", .{ d.syms.items[u.k.sym], have.arity, if (have.arity == 1) "" else "s", have.line, u.k.arity });
                } else seen.put(d.a, u.k.sym, .{ .arity = u.k.arity, .line = u.line }) catch return d.fail(.no_memory, 0, "out of memory", .{});
            }
        }
        // layering: no recursion through negation, over every clause loaded and new
        var edges = std.ArrayListUnmanaged(logic.Edge){};
        defer edges.deinit(d.a);
        const addEdges = struct {
            fn f(dd: *Db, e: *std.ArrayListUnmanaged(logic.Edge), cl: *const Clause) !void {
                const h = predOf(cl, cl.head).sym;
                for (cl.body) |l| if (l.kind != .cmp) {
                    try e.append(dd.a, .{ .from = predOf(cl, l.t).sym, .to = h, .neg = l.kind == .neg, .line = l.line });
                };
            }
        }.f;
        for (d.clauses.items) |*cl| addEdges(d, &edges, cl) catch return d.fail(.no_memory, 0, "out of memory", .{});
        for (out.clauses.items) |*cl| addEdges(d, &edges, cl) catch return d.fail(.no_memory, 0, "out of memory", .{});
        var g = logic.Graph.build(d.a, d.syms.items.len, edges.items) catch return d.fail(.no_memory, 0, "out of memory", .{});
        defer g.deinit(d.a);
        for (edges.items) |e| if (e.neg and g.comp[e.from] == g.comp[e.to]) {
            if (e.from == e.to)
                return d.fail(.negation_cycle, e.line, "{s} depends on 'not {s}', itself: recursion through negation has no layering", .{ d.syms.items[e.to], d.syms.items[e.from] });
            return d.fail(.negation_cycle, e.line, "{s} depends on 'not {s}', and {s} depends on {s} again: recursion through negation has no layering", .{ d.syms.items[e.to], d.syms.items[e.from], d.syms.items[e.from], d.syms.items[e.to] });
        };
        return null;
    }

    fn commit(d: *Db, out: *Parsed) !void {
        if (out.steps_line > 0) {
            d.steps = out.steps;
            d.steps_declared = true;
        }
        if (out.depth_line > 0) {
            d.depth = out.depth;
            d.depth_declared = true;
        }
        for (out.clauses.items) |cl| {
            const idx: u32 = @intCast(d.clauses.items.len);
            try d.clauses.append(d.a, cl);
            const k = predOf(&cl, cl.head);
            const gop = try d.preds.getOrPut(d.a, k);
            if (!gop.found_existing) gop.value_ptr.* = .{};
            const pc = gop.value_ptr;
            try pc.all.append(d.a, idx);
            const hc = cl.cells[cl.head];
            if (hc.kind == .fun and hc.b > 0) {
                const fc = cl.cells[cl.args[hc.c]];
                if (fc.kind == .v) {
                    try pc.open_first.append(d.a, idx);
                } else {
                    const fk = firstKey(fc.kind == .fun, fc.a, fc.b);
                    const fg = try pc.by_first.getOrPut(d.a, fk);
                    if (!fg.found_existing) fg.value_ptr.* = .{};
                    try fg.value_ptr.append(d.a, idx);
                }
            }
            const ag = try d.arity_of.getOrPut(d.a, k.sym);
            if (!ag.found_existing) ag.value_ptr.* = .{ .arity = k.arity, .line = cl.line };
            for (cl.body) |l| if (l.kind != .cmp) {
                const bk = predOf(&cl, l.t);
                const bg = try d.arity_of.getOrPut(d.a, bk.sym);
                if (!bg.found_existing) bg.value_ptr.* = .{ .arity = bk.arity, .line = l.line };
            };
        }
        out.clauses.clearRetainingCapacity(); // ownership moved
        d.clearSearch(); // kept answers belong to the program they came from
    }

    // ---- asking

    /// Answers a question: a conjunction of goals, `path(a, X), not edge(X, _)`. Every answer is kept, in the order
    /// found; Answers() and Value() read them. The search runs on a thread of its own, so its depth is the declared
    /// limit and never the caller's stack.
    pub fn ask(d: *Db, text: []const u8) Code {
        d.code = .none;
        d.clearResults();
        d.steps_used = 0;
        d.depth_used = 0;
        var timer = std.time.Timer.start() catch unreachable;
        defer d.ask_ns = timer.read();
        // the question becomes a clause: ?q(V1, ..., Vn) :- goals. -- its table's answers are the question's
        var out = Parsed{};
        defer out.deinit(d.a);
        var ps = Parser{ .d = d, .src = text, .out = &out };
        if (ps.question()) |c| return c;
        if (d.judge(&out)) |c| return c;
        const qc = out.clauses.items[0];
        for (qc.var_names[0..ps.q_named]) |n| d.q_vars.append(d.a, d.a.dupe(u8, n) catch return d.fail(.no_memory, 0, "out of memory", .{})) catch return d.fail(.no_memory, 0, "out of memory", .{});
        var run = Run{ .d = d, .q = &out.clauses.items[0] };
        const th = std.Thread.spawn(.{ .stack_size = STACK_BYTES }, Run.go, .{&run}) catch return d.fail(.no_memory, 0, "the search's thread could not start", .{});
        th.join();
        d.tables_used = @intCast(d.tables.count());
        // a search that was stopped leaves tables half solved: they are dropped, so no later question reads them
        if (run.code != .none) d.clearSearch();
        return run.code;
    }

    const Run = struct {
        d: *Db,
        q: *const Clause,
        code: Code = .none,

        fn go(r: *Run) void {
            r.code = r.d.solveQuestion(r.q);
        }
    };

    fn solveQuestion(d: *Db, q: *const Clause) Code {
        // a fresh search over the kept tables of this program: the question's own clause is solved directly
        d.heap.clearRetainingCapacity();
        d.hargs.clearRetainingCapacity();
        d.trail.clearRetainingCapacity();
        d.stack.clearRetainingCapacity();
        const vars = d.a.alloc(u32, q.nvars) catch return d.fail(.no_memory, 0, "out of memory", .{});
        defer d.a.free(vars);
        @memset(vars, NONE);
        const head = d.build(q.cells, q.args, q.head, vars) catch return d.fail(.no_memory, 0, "out of memory", .{});
        const goals = d.goalsOf(q, vars) catch return d.fail(.no_memory, 0, "out of memory", .{});
        defer d.freeGoals(goals);
        var k = Cont{ .f = Cont.collect, .head = head };
        d.solveBody(goals, 0, 1, &k) catch |e| switch (e) {
            error.Stop => return d.code,
            error.OutOfMemory => return d.fail(.no_memory, 0, "out of memory", .{}),
        };
        return .none;
    }

    // ---- terms on the heap

    fn newVar(d: *Db) !u32 {
        const i: u32 = @intCast(d.heap.items.len);
        try d.heap.append(d.a, .{ .kind = .ref, .a = i });
        return i;
    }

    /// a template term on the heap, its variables mapped through `vars` (NONE: make a fresh one)
    fn build(d: *Db, cells: []const TCell, args: []const u32, at: u32, vars: []u32) Allocator.Error!u32 {
        const c = cells[at];
        switch (c.kind) {
            .v => {
                if (vars[c.a] == NONE) vars[c.a] = try d.newVar();
                return vars[c.a];
            },
            .atom => {
                const i: u32 = @intCast(d.heap.items.len);
                try d.heap.append(d.a, .{ .kind = .atom, .a = c.a });
                return i;
            },
            .fun => {
                var tmp: [MAX_ARITY]u32 = undefined;
                for (0..c.b) |j| tmp[j] = try d.build(cells, args, args[c.c + j], vars);
                const start: u32 = @intCast(d.hargs.items.len);
                try d.hargs.appendSlice(d.a, tmp[0..c.b]);
                const i: u32 = @intCast(d.heap.items.len);
                try d.heap.append(d.a, .{ .kind = .fun, .a = c.a, .b = c.b, .c = start });
                return i;
            },
        }
    }

    fn deref(d: *const Db, x: u32) u32 {
        var i = x;
        while (d.heap.items[i].kind == .ref and d.heap.items[i].a != i) i = d.heap.items[i].a;
        return i;
    }

    fn occurs(d: *const Db, v: u32, t: u32) bool {
        const x = d.deref(t);
        if (x == v) return true;
        const c = d.heap.items[x];
        if (c.kind != .fun) return false;
        for (0..c.b) |j| if (d.occurs(v, d.hargs.items[c.c + j])) return true;
        return false;
    }

    fn bind(d: *Db, v: u32, t: u32) !void {
        d.heap.items[v].a = t;
        try d.trail.append(d.a, v);
    }

    fn unify(d: *Db, x0: u32, y0: u32) Allocator.Error!bool {
        const x = d.deref(x0);
        const y = d.deref(y0);
        if (x == y) return true;
        const cx = d.heap.items[x];
        const cy = d.heap.items[y];
        if (cx.kind == .ref) {
            if (d.occurs(x, y)) return false;
            try d.bind(x, y);
            return true;
        }
        if (cy.kind == .ref) {
            if (d.occurs(y, x)) return false;
            try d.bind(y, x);
            return true;
        }
        if (cx.kind != cy.kind or cx.a != cy.a) return false;
        if (cx.kind == .atom) return true;
        if (cx.b != cy.b) return false;
        for (0..cx.b) |j| if (!try d.unify(d.hargs.items[cx.c + j], d.hargs.items[cy.c + j])) return false;
        return true;
    }

    const Mark = struct { heap: usize, hargs: usize, trail: usize };

    fn mark(d: *const Db) Mark {
        return .{ .heap = d.heap.items.len, .hargs = d.hargs.items.len, .trail = d.trail.items.len };
    }

    fn undo(d: *Db, m: Mark) void {
        while (d.trail.items.len > m.trail) {
            const v = d.trail.pop().?;
            d.heap.items[v].a = v;
        }
        d.heap.shrinkRetainingCapacity(m.heap);
        d.hargs.shrinkRetainingCapacity(m.hargs);
    }

    /// the variant of a term: its text with unbound variables numbered by first appearance
    fn variant(d: *Db, t: u32, out: *std.ArrayListUnmanaged(u8)) Allocator.Error!void {
        var names = std.AutoHashMapUnmanaged(u32, u32){};
        defer names.deinit(d.a);
        try d.writeTerm(t, out, &names, true);
    }

    fn writeTerm(d: *Db, t: u32, out: *std.ArrayListUnmanaged(u8), names: *std.AutoHashMapUnmanaged(u32, u32), canonical: bool) Allocator.Error!void {
        const x = d.deref(t);
        const c = d.heap.items[x];
        const w = out.writer(d.a);
        switch (c.kind) {
            .ref => {
                const gop = try names.getOrPut(d.a, x);
                if (!gop.found_existing) gop.value_ptr.* = names.count() - 1;
                try w.print("_G{d}", .{gop.value_ptr.*});
            },
            .atom => {
                const name = d.syms.items[c.a];
                if (std.mem.eql(u8, name, "[]")) try w.writeAll("[]") else try logic.writeSym(name, w);
            },
            .fun => {
                if (!canonical and std.mem.eql(u8, d.syms.items[c.a], ".") and c.b == 2) return d.writeList(x, out, names);
                try logic.writeSym(d.syms.items[c.a], w);
                try w.writeByte('(');
                for (0..c.b) |j| {
                    if (j > 0) try w.writeAll(if (canonical) "," else ", ");
                    try d.writeTerm(d.hargs.items[c.c + j], out, names, canonical);
                }
                try w.writeByte(')');
            },
        }
    }

    fn writeList(d: *Db, t: u32, out: *std.ArrayListUnmanaged(u8), names: *std.AutoHashMapUnmanaged(u32, u32)) Allocator.Error!void {
        const w = out.writer(d.a);
        try w.writeByte('[');
        var x = d.deref(t);
        var first = true;
        while (true) {
            const c = d.heap.items[x];
            if (c.kind == .fun and c.b == 2 and std.mem.eql(u8, d.syms.items[c.a], ".")) {
                if (!first) try w.writeAll(", ");
                first = false;
                try d.writeTerm(d.hargs.items[c.c], out, names, false);
                x = d.deref(d.hargs.items[c.c + 1]);
                continue;
            }
            if (c.kind == .atom and std.mem.eql(u8, d.syms.items[c.a], "[]")) break;
            try w.writeAll(" | ");
            try d.writeTerm(x, out, names, false);
            break;
        }
        try w.writeByte(']');
    }

    /// keeps the term as an answer of the table; false when it was kept already
    fn keep(d: *Db, t: *Table, term: u32, depth_limit: u32) (Stop || Allocator.Error)!bool {
        d.keybuf.clearRetainingCapacity();
        try d.variant(term, &d.keybuf);
        if (t.seen.contains(d.keybuf.items)) return false;
        var vars = std.AutoHashMapUnmanaged(u32, u32){};
        defer vars.deinit(d.a);
        const root = try d.capture(t, term, &vars, 0, depth_limit);
        try t.seen.put(d.a, try d.a.dupe(u8, d.keybuf.items), {});
        try t.answers.append(d.a, .{ .root = root, .nvars = vars.count() });
        d.answers_total += 1;
        return true;
    }

    fn capture(d: *Db, t: *Table, term: u32, vars: *std.AutoHashMapUnmanaged(u32, u32), level: u32, depth_limit: u32) (Stop || Allocator.Error)!u32 {
        if (level > depth_limit) {
            _ = d.fail(.depth_limit, 0, "an answer holds a term nested deeper than the depth limit, {d}", .{depth_limit});
            return error.Stop;
        }
        const x = d.deref(term);
        const c = d.heap.items[x];
        switch (c.kind) {
            .ref => {
                const gop = try vars.getOrPut(d.a, x);
                if (!gop.found_existing) gop.value_ptr.* = vars.count() - 1;
                const i: u32 = @intCast(t.cells.items.len);
                try t.cells.append(d.a, .{ .kind = .v, .a = gop.value_ptr.* });
                return i;
            },
            .atom => {
                const i: u32 = @intCast(t.cells.items.len);
                try t.cells.append(d.a, .{ .kind = .atom, .a = c.a });
                return i;
            },
            .fun => {
                var tmp: [MAX_ARITY]u32 = undefined;
                for (0..c.b) |j| tmp[j] = try d.capture(t, d.hargs.items[c.c + j], vars, level + 1, depth_limit);
                const start: u32 = @intCast(t.args.items.len);
                try t.args.appendSlice(d.a, tmp[0..c.b]);
                const i: u32 = @intCast(t.cells.items.len);
                try t.cells.append(d.a, .{ .kind = .fun, .a = c.a, .b = c.b, .c = start });
                return i;
            },
        }
    }

    // ---- the search

    /// anon: for a goal under not, the heap cells of its `_` unknowns -- they read "any value", as in tier 1
    const Goal = struct { kind: Kind, op: Op = .eq, t: u32 = NONE, l: u32 = NONE, r: u32 = NONE, anon: []const u32 = &.{} };

    const Cont = struct {
        f: *const fn (*Db, *const Cont) (Stop || Allocator.Error)!void,
        // body continuation
        goals: []const Goal = &.{},
        i: usize = 0,
        depth: u32 = 0,
        next: ?*const Cont = null,
        // answer continuation
        table: ?*Table = null,
        head: u32 = NONE,

        fn body(d: *Db, k: *const Cont) (Stop || Allocator.Error)!void {
            return d.solveBody(k.goals, k.i, k.depth, k.next.?);
        }
        fn answer(d: *Db, k: *const Cont) (Stop || Allocator.Error)!void {
            _ = try d.keep(k.table.?, k.head, d.depth);
        }
        fn collect(d: *Db, k: *const Cont) (Stop || Allocator.Error)!void {
            // the question's own answers: the values of its named unknowns, as text, once each
            const qh = d.heap.items[d.deref(k.head)];
            var row = std.ArrayListUnmanaged([]u8){};
            errdefer {
                for (row.items) |s| d.a.free(s);
                row.deinit(d.a);
            }
            var names = std.AutoHashMapUnmanaged(u32, u32){};
            defer names.deinit(d.a);
            var key = std.ArrayListUnmanaged(u8){};
            defer key.deinit(d.a);
            for (0..d.q_vars.items.len) |j| {
                var s = std.ArrayListUnmanaged(u8){};
                errdefer s.deinit(d.a);
                if (qh.kind == .fun) try d.writeTerm(d.hargs.items[qh.c + j], &s, &names, false);
                try key.appendSlice(d.a, s.items);
                try key.append(d.a, 0);
                try row.append(d.a, try s.toOwnedSlice(d.a));
            }
            if (d.result_seen.contains(key.items)) {
                for (row.items) |s| d.a.free(s);
                row.deinit(d.a);
                return;
            }
            try d.result_seen.put(d.a, try d.a.dupe(u8, key.items), {});
            try d.results.append(d.a, row);
        }
    };

    fn goalsOf(d: *Db, cl: *const Clause, vars: []u32) Allocator.Error![]Goal {
        const out = try d.a.alloc(Goal, cl.body.len);
        for (cl.body, 0..) |l, i| {
            out[i] = switch (l.kind) {
                .pos => .{ .kind = .pos, .t = try d.build(cl.cells, cl.args, l.t, vars) },
                .neg => blk: {
                    const t = try d.build(cl.cells, cl.args, l.t, vars);
                    var anon = std.ArrayListUnmanaged(u32){};
                    for (cl.var_names, 0..) |n, v| if (n[0] == '_' and vars[v] != NONE) {
                        try anon.append(d.a, vars[v]);
                    };
                    break :blk .{ .kind = .neg, .t = t, .anon = try anon.toOwnedSlice(d.a) };
                },
                .cmp => .{ .kind = .cmp, .op = l.op, .l = try d.build(cl.cells, cl.args, l.l, vars), .r = try d.build(cl.cells, cl.args, l.r, vars) },
            };
        }
        return out;
    }

    fn freeGoals(d: *Db, goals: []Goal) void {
        for (goals) |g| d.a.free(g.anon);
        d.a.free(goals);
    }

    /// ground but for the given unbound cells
    fn isGroundBut(d: *const Db, t: u32, anon: []const u32) bool {
        const x = d.deref(t);
        const c = d.heap.items[x];
        if (c.kind == .ref) return std.mem.indexOfScalar(u32, anon, x) != null;
        if (c.kind == .atom) return true;
        for (0..c.b) |j| if (!d.isGroundBut(d.hargs.items[c.c + j], anon)) return false;
        return true;
    }

    fn step(d: *Db) Stop!void {
        d.steps_used += 1;
        if (d.steps_used > d.steps) {
            _ = d.fail(.step_budget, 0, "the search reached its step budget of {d} ({s})", .{ d.steps, if (d.steps_declared) "declared" else "the default" });
            return error.Stop;
        }
    }

    fn solveBody(d: *Db, goals: []const Goal, i: usize, depth: u32, k: *const Cont) (Stop || Allocator.Error)!void {
        if (i == goals.len) return k.f(d, k);
        const g = goals[i];
        const next = Cont{ .f = Cont.body, .goals = goals, .i = i + 1, .depth = depth, .next = k };
        switch (g.kind) {
            .pos => try d.call(g.t, depth + 1, &next),
            .neg => {
                if (!d.isGroundBut(g.t, g.anon)) {
                    var s = std.ArrayListUnmanaged(u8){};
                    defer s.deinit(d.a);
                    var names = std.AutoHashMapUnmanaged(u32, u32){};
                    defer names.deinit(d.a);
                    d.writeTerm(g.t, &s, &names, false) catch {};
                    _ = d.fail(.flounder, 0, "'not {s}' is asked while it holds an unknown; a goal under not is asked with constants, and _ for any value", .{s.items});
                    return error.Stop;
                }
                const t = try d.tableFor(g.t, depth + 1);
                if (t.status != .complete) {
                    _ = d.fail(.negation_cycle, 0, "a goal under not was asked before its predicate was complete", .{});
                    return error.Stop;
                }
                if (t.answers.items.len == 0) try next.f(d, &next);
            },
            .cmp => {
                switch (g.op) {
                    .eq => {
                        const m = d.mark();
                        if (try d.unify(g.l, g.r)) try next.f(d, &next);
                        d.undo(m);
                    },
                    .ne => {
                        const m = d.mark();
                        const u = try d.unify(g.l, g.r);
                        d.undo(m);
                        if (!u) try next.f(d, &next);
                    },
                    else => {
                        const x = d.heap.items[d.deref(g.l)];
                        const y = d.heap.items[d.deref(g.r)];
                        if (x.kind != .atom or y.kind != .atom) {
                            _ = d.fail(.unbound_comparison, 0, "an ordering compares terms that are not both constants", .{});
                            return error.Stop;
                        }
                        if (d.compare(g.op, x.a, y.a)) try next.f(d, &next);
                    },
                }
            },
        }
    }

    fn compare(d: *const Db, op: Op, x: u32, y: u32) bool {
        const nx = d.nums.items[x];
        const ny = d.nums.items[y];
        const ord: std.math.Order = if (nx != null and ny != null) std.math.order(nx.?, ny.?) else std.mem.order(u8, d.syms.items[x], d.syms.items[y]);
        return switch (op) {
            .lt => ord == .lt,
            .gt => ord == .gt,
            .le => ord != .gt,
            .ge => ord != .lt,
            else => false,
        };
    }

    /// a goal: its table, solved (or being solved), then each kept answer unified with the goal in turn
    fn call(d: *Db, goal: u32, depth: u32, k: *const Cont) (Stop || Allocator.Error)!void {
        const t = try d.tableFor(goal, depth);
        var i: usize = 0;
        // answers found while this loop runs are read too: they are appended, and read by index
        while (i < t.answers.items.len) : (i += 1) {
            try d.step();
            const m = d.mark();
            const ans = t.answers.items[i];
            const vars = try d.a.alloc(u32, ans.nvars);
            defer d.a.free(vars);
            @memset(vars, NONE);
            const inst = try d.build(t.cells.items, t.args.items, ans.root, vars);
            if (try d.unify(goal, inst)) try k.f(d, k);
            d.undo(m);
        }
    }

    fn tableFor(d: *Db, goal: u32, depth: u32) (Stop || Allocator.Error)!*Table {
        if (depth > d.depth) {
            _ = d.fail(.depth_limit, 0, "the search nested {d} goals, past its depth limit of {d} ({s})", .{ depth, d.depth, if (d.depth_declared) "declared" else "the default" });
            return error.Stop;
        }
        if (depth > d.depth_used) d.depth_used = depth;
        d.keybuf.clearRetainingCapacity();
        try d.variant(goal, &d.keybuf);
        if (d.tables.get(d.keybuf.items)) |t| {
            switch (t.status) {
                .complete => return t,
                .in_progress => {
                    // a call met again while it is solved: it reads what is kept; the table it was met from
                    // cannot complete before this one
                    const top = d.stack.items[d.stack.items.len - 1];
                    if (t.dfn < top.low) top.low = t.dfn;
                    return t;
                },
                .incomplete => {
                    if (t.pass != d.pass) try d.evaluate(t, goal, depth);
                    if (d.stack.items.len > 0) {
                        const top = d.stack.items[d.stack.items.len - 1];
                        if (t.low < top.low) top.low = t.low;
                    }
                    return t;
                },
            }
        }
        const t = try d.a.create(Table);
        t.* = .{ .key = try d.a.dupe(u8, d.keybuf.items), .status = .in_progress, .dfn = d.next_dfn, .low = d.next_dfn };
        d.next_dfn += 1;
        try d.tables.put(d.a, t.key, t);
        try d.evaluate(t, goal, depth);
        if (t.status != .complete and d.stack.items.len > 0) {
            const top = d.stack.items[d.stack.items.len - 1];
            if (t.low < top.low) top.low = t.low;
        }
        return t;
    }

    /// The clauses of the goal's predicate, repeated until a whole pass adds no answer anywhere (when this table
    /// leads), or once (when it depends on a table still being solved, which repeats it).
    fn evaluate(d: *Db, t: *Table, goal: u32, depth: u32) (Stop || Allocator.Error)!void {
        const gc = d.heap.items[d.deref(goal)];
        const key = PredKey{ .sym = gc.a, .arity = if (gc.kind == .fun) gc.b else 0 };
        const pc = d.preds.getPtr(key);
        // the clauses this goal can match: by its first argument when that is bound
        var named: []const u32 = &.{};
        var open: []const u32 = &.{};
        var indexed = false;
        if (pc) |c| {
            named = c.all.items;
            if (gc.kind == .fun and gc.b > 0) {
                const fa = d.heap.items[d.deref(d.hargs.items[gc.c])];
                if (fa.kind != .ref) {
                    indexed = true;
                    named = if (c.by_first.getPtr(firstKey(fa.kind == .fun, fa.a, fa.b))) |l| l.items else &.{};
                    open = c.open_first.items;
                }
            }
        }
        try d.stack.append(d.a, t);
        defer _ = d.stack.pop();
        t.status = .in_progress;
        while (true) {
            // a table that leads so far starts a pass; a table that depends on one is solved once in its pass
            if (t.low >= t.dfn) d.pass += 1;
            t.pass = d.pass;
            const before = d.answers_total;
            // the two lists merged in clause order (one list when the goal is not indexed)
            var ia: usize = 0;
            var ib: usize = 0;
            while (ia < named.len or (indexed and ib < open.len)) {
                var ci: u32 = undefined;
                if (!indexed or ib >= open.len or (ia < named.len and named[ia] < open[ib])) {
                    ci = named[ia];
                    ia += 1;
                } else {
                    ci = open[ib];
                    ib += 1;
                }
                try d.step();
                const cl = &d.clauses.items[ci];
                const m = d.mark();
                const vars = try d.a.alloc(u32, cl.nvars);
                defer d.a.free(vars);
                @memset(vars, NONE);
                const head = try d.build(cl.cells, cl.args, cl.head, vars);
                if (try d.unify(goal, head)) {
                    const goals = try d.goalsOf(cl, vars);
                    defer d.freeGoals(goals);
                    const k = Cont{ .f = Cont.answer, .table = t, .head = goal };
                    try d.solveBody(goals, 0, depth, &k);
                }
                d.undo(m);
            }
            if (d.answers_total == before) break;
            if (t.low < t.dfn) break; // not a leader: the table it depends on repeats the pass
        }
        if (t.low >= t.dfn) {
            // this table leads: it and every table met under it that waited on it are complete
            var j: usize = 0;
            while (j < d.waiting.items.len) {
                const u = d.waiting.items[j];
                if (u.dfn >= t.dfn) {
                    u.status = .complete;
                    u.listed = false;
                    _ = d.waiting.swapRemove(j);
                } else j += 1;
            }
            t.status = .complete;
        } else {
            if (!t.listed) try d.waiting.append(d.a, t);
            t.listed = true;
            t.status = .incomplete;
        }
    }
};

fn freeClause(a: Allocator, cl: Clause) void {
    a.free(cl.cells);
    a.free(cl.args);
    a.free(cl.body);
    for (cl.var_names) |n| a.free(n);
    a.free(cl.var_names);
    a.free(cl.text);
}

// ---------------------------------------------------------------- parser

const Parsed = struct {
    clauses: std.ArrayListUnmanaged(Clause) = .{},
    steps: u64 = 0,
    steps_line: u32 = 0,
    steps_bad: bool = false,
    depth: u32 = 0,
    depth_line: u32 = 0,
    depth_bad: bool = false,

    fn deinit(p: *Parsed, a: Allocator) void {
        for (p.clauses.items) |cl| freeClause(a, cl);
        p.clauses.deinit(a);
    }
};

const Tok = enum { ident, variable, number, string, lparen, rparen, lbrack, rbrack, bar, comma, dot, implies, op, kw_not, directive, eof, bad };

const Parser = struct {
    d: *Db,
    src: []const u8,
    out: *Parsed,
    i: usize = 0,
    line: u32 = 1,
    col_start: usize = 0,
    tok: Tok = .eof,
    tline: u32 = 1,
    tcol: usize = 1,
    text: []const u8 = "",
    op: Op = .eq,
    sbuf: std.ArrayListUnmanaged(u8) = .{},
    // the clause being built
    cells: std.ArrayListUnmanaged(TCell) = .{},
    args: std.ArrayListUnmanaged(u32) = .{},
    vnames: std.ArrayListUnmanaged([]const u8) = .{},
    q_named: usize = 0,

    fn err(ps: *Parser, comptime fmt: []const u8, args: anytype) Code {
        const d = ps.d;
        d.code = .syntax;
        d.msg.clearRetainingCapacity();
        const w = d.msg.writer(d.a);
        w.print("LOGIC-SYNTAX line {d} column {d}: ", .{ ps.tline, ps.tcol }) catch {};
        w.print(fmt, args) catch {};
        return .syntax;
    }

    fn found(ps: *const Parser) []const u8 {
        return if (ps.tok == .eof) "the end of the text" else ps.text;
    }

    fn skip(ps: *Parser) void {
        while (ps.i < ps.src.len) {
            const c = ps.src[ps.i];
            if (c == '\n') {
                ps.line += 1;
                ps.i += 1;
                ps.col_start = ps.i;
            } else if (c == ' ' or c == '\t' or c == '\r') {
                ps.i += 1;
            } else if (c == '%' or (c == '/' and ps.i + 1 < ps.src.len and ps.src[ps.i + 1] == '/')) {
                while (ps.i < ps.src.len and ps.src[ps.i] != '\n') ps.i += 1;
            } else break;
        }
    }

    fn next(ps: *Parser) void {
        ps.skip();
        ps.tline = ps.line;
        ps.tcol = ps.i - ps.col_start + 1;
        if (ps.i >= ps.src.len) {
            ps.tok = .eof;
            ps.text = "";
            return;
        }
        const s = ps.src;
        const c = s[ps.i];
        const st = ps.i;
        if (std.ascii.isAlphabetic(c) or c == '_') {
            while (ps.i < s.len and (std.ascii.isAlphanumeric(s[ps.i]) or s[ps.i] == '_')) ps.i += 1;
            ps.text = s[st..ps.i];
            if (std.mem.eql(u8, ps.text, "not")) ps.tok = .kw_not else ps.tok = if (c == '_' or std.ascii.isUpper(c)) .variable else .ident;
            return;
        }
        if (std.ascii.isDigit(c) or (c == '-' and ps.i + 1 < s.len and std.ascii.isDigit(s[ps.i + 1]))) {
            ps.i += 1;
            while (ps.i < s.len and std.ascii.isDigit(s[ps.i])) ps.i += 1;
            if (ps.i + 1 < s.len and s[ps.i] == '.' and std.ascii.isDigit(s[ps.i + 1])) {
                ps.i += 1;
                while (ps.i < s.len and std.ascii.isDigit(s[ps.i])) ps.i += 1;
            }
            ps.text = s[st..ps.i];
            ps.tok = .number;
            return;
        }
        if (c == '"') {
            ps.sbuf.clearRetainingCapacity();
            ps.i += 1;
            while (ps.i < s.len and s[ps.i] != '"' and s[ps.i] != '\n') {
                if (s[ps.i] == '\\' and ps.i + 1 < s.len) ps.i += 1;
                ps.sbuf.append(ps.d.a, s[ps.i]) catch {};
                ps.i += 1;
            }
            if (ps.i >= s.len or s[ps.i] != '"') {
                ps.tok = .bad;
                ps.text = "an unclosed text";
                return;
            }
            ps.i += 1;
            ps.text = ps.sbuf.items;
            ps.tok = .string;
            return;
        }
        ps.i += 1;
        switch (c) {
            '(' => ps.tok = .lparen,
            ')' => ps.tok = .rparen,
            '[' => ps.tok = .lbrack,
            ']' => ps.tok = .rbrack,
            '|' => ps.tok = .bar,
            ',' => ps.tok = .comma,
            '.' => ps.tok = .dot,
            ':' => {
                if (ps.i < s.len and s[ps.i] == '-') {
                    ps.i += 1;
                    ps.tok = .implies;
                } else ps.tok = .bad;
            },
            '<', '>', '=', '!' => {
                const two = ps.i < s.len and s[ps.i] == '=';
                if (two) ps.i += 1;
                ps.tok = .op;
                ps.op = switch (c) {
                    '<' => if (two) .le else .lt,
                    '>' => if (two) .ge else .gt,
                    '=' => .eq,
                    else => if (two) .ne else blk: {
                        ps.tok = .bad;
                        break :blk .eq;
                    },
                };
            },
            '#' => {
                while (ps.i < s.len and std.ascii.isAlphabetic(s[ps.i])) ps.i += 1;
                ps.tok = .directive;
            },
            else => ps.tok = .bad,
        }
        ps.text = s[st..ps.i];
    }

    fn resetClause(ps: *Parser) void {
        const a = ps.d.a;
        ps.cells.clearRetainingCapacity();
        ps.args.clearRetainingCapacity();
        for (ps.vnames.items) |n| a.free(n);
        ps.vnames.clearRetainingCapacity();
    }

    fn deinitAll(ps: *Parser) void {
        const a = ps.d.a;
        ps.sbuf.deinit(a);
        ps.cells.deinit(a);
        ps.args.deinit(a);
        for (ps.vnames.items) |n| a.free(n);
        ps.vnames.deinit(a);
    }

    fn program(ps: *Parser) ?Code {
        defer ps.deinitAll();
        ps.next();
        while (ps.tok != .eof) {
            if (ps.tok == .directive) {
                if (ps.directive()) |c| return c;
                continue;
            }
            if (ps.clause(false)) |c| return c;
        }
        return null;
    }

    /// a question: goals, an optional final '.'; it becomes the clause ?q(named unknowns) :- goals.
    fn question(ps: *Parser) ?Code {
        defer ps.deinitAll();
        ps.next();
        return ps.clause(true);
    }

    fn directive(ps: *Parser) ?Code {
        const is_steps = std.mem.eql(u8, ps.text, "#steps");
        const is_depth = std.mem.eql(u8, ps.text, "#depth");
        if (!is_steps and !is_depth) return ps.err("'{s}' is not a directive here; the directives are #steps and #depth", .{ps.text});
        const line = ps.tline;
        ps.next();
        var bad = true;
        var v: u64 = 0;
        if (ps.tok == .number) {
            v = std.fmt.parseInt(u64, ps.text, 10) catch 0;
            bad = v < 1 or v > (if (is_steps) MAX_STEPS else MAX_DEPTH);
            ps.next();
        } else while (ps.tok != .dot and ps.tok != .eof) ps.next();
        if (ps.tok != .dot) return ps.err("a directive ends with '.'", .{});
        ps.next();
        if (is_steps) {
            ps.out.steps_line = line;
            ps.out.steps_bad = bad;
            ps.out.steps = v;
        } else {
            ps.out.depth_line = line;
            ps.out.depth_bad = bad;
            ps.out.depth = @intCast(@min(v, MAX_DEPTH));
        }
        return null;
    }

    fn varId(ps: *Parser, name: []const u8) !u32 {
        if (!std.mem.eql(u8, name, "_")) {
            for (ps.vnames.items, 0..) |n, i| if (std.mem.eql(u8, n, name)) return @intCast(i);
        }
        try ps.vnames.append(ps.d.a, try ps.d.a.dupe(u8, name));
        return @intCast(ps.vnames.items.len - 1);
    }

    fn cell(ps: *Parser, c: TCell) !u32 {
        try ps.cells.append(ps.d.a, c);
        return @intCast(ps.cells.items.len - 1);
    }

    fn funCell(ps: *Parser, sym: u32, kids: []const u32) !u32 {
        const start: u32 = @intCast(ps.args.items.len);
        try ps.args.appendSlice(ps.d.a, kids);
        return ps.cell(.{ .kind = .fun, .a = sym, .b = @intCast(kids.len), .c = start });
    }

    /// term := Var | const | name '(' term, ... ')' | '[' ']' | '[' term, ... [ '|' term ] ']'
    fn term(ps: *Parser) anyerror!?u32 {
        switch (ps.tok) {
            .variable => {
                const id = try ps.varId(ps.text);
                ps.next();
                return try ps.cell(.{ .kind = .v, .a = id });
            },
            .number, .string => {
                const sym = try ps.d.intern(ps.text);
                ps.next();
                return try ps.cell(.{ .kind = .atom, .a = sym });
            },
            .ident => {
                const sym = try ps.d.intern(ps.text);
                ps.next();
                if (ps.tok != .lparen) return try ps.cell(.{ .kind = .atom, .a = sym });
                ps.next();
                var kids = std.ArrayListUnmanaged(u32){};
                defer kids.deinit(ps.d.a);
                while (true) {
                    const k = (try ps.term()) orelse {
                        _ = ps.err("expected a term, found '{s}'", .{ps.found()});
                        return error.Syntax;
                    };
                    try kids.append(ps.d.a, k);
                    if (ps.tok == .comma) {
                        ps.next();
                        continue;
                    }
                    if (ps.tok == .rparen) {
                        ps.next();
                        break;
                    }
                    _ = ps.err("expected ',' or ')' after an argument, found '{s}'", .{ps.found()});
                    return error.Syntax;
                }
                if (kids.items.len > MAX_ARITY) {
                    _ = ps.d.fail(.arity_limit, ps.tline, "a term has {d} arguments; the limit is {d}", .{ kids.items.len, MAX_ARITY });
                    return error.Syntax;
                }
                return try ps.funCell(sym, kids.items);
            },
            .lbrack => {
                ps.next();
                const nil = try ps.d.intern("[]");
                if (ps.tok == .rbrack) {
                    ps.next();
                    return try ps.cell(.{ .kind = .atom, .a = nil });
                }
                var items = std.ArrayListUnmanaged(u32){};
                defer items.deinit(ps.d.a);
                var tail: ?u32 = null;
                while (true) {
                    const k = (try ps.term()) orelse {
                        _ = ps.err("expected a term in a list, found '{s}'", .{ps.found()});
                        return error.Syntax;
                    };
                    try items.append(ps.d.a, k);
                    if (ps.tok == .comma) {
                        ps.next();
                        continue;
                    }
                    if (ps.tok == .bar) {
                        ps.next();
                        tail = (try ps.term()) orelse {
                            _ = ps.err("expected the tail of a list after '|', found '{s}'", .{ps.found()});
                            return error.Syntax;
                        };
                    }
                    if (ps.tok != .rbrack) {
                        _ = ps.err("a list ends with ']', found '{s}'", .{ps.found()});
                        return error.Syntax;
                    }
                    ps.next();
                    break;
                }
                const dot = try ps.d.intern(".");
                var acc: u32 = tail orelse try ps.cell(.{ .kind = .atom, .a = nil });
                var j = items.items.len;
                while (j > 0) {
                    j -= 1;
                    acc = try ps.funCell(dot, &.{ items.items[j], acc });
                }
                return acc;
            },
            else => return null,
        }
    }

    fn clause(ps: *Parser, is_question: bool) ?Code {
        return ps.clauseInner(is_question) catch |e| switch (e) {
            // a refusal raised while parsing names its own code (a term past the arity limit is
            // LOGIC-ARITY-LIMIT, not LOGIC-SYNTAX); one raised with no code set is syntax
            error.Syntax => if (ps.d.code == .none) .syntax else ps.d.code,
            else => ps.d.fail(.no_memory, 0, "out of memory while parsing", .{}),
        };
    }

    fn clauseInner(ps: *Parser, is_question: bool) anyerror!?Code {
        const a = ps.d.a;
        ps.resetClause();
        const start = if (ps.tok == .eof) ps.i else ps.i - ps.text.len;
        const line = ps.tline;
        var head: u32 = NONE;
        if (!is_question) {
            if (ps.tok != .ident) return ps.err("a clause begins with a predicate name (a lowercase letter), found '{s}'", .{ps.found()});
            head = (try ps.term()).?;
            if (ps.tok != .implies and ps.tok != .dot) return ps.err("a clause ends with '.', found '{s}'", .{ps.found()});
        }
        var body = std.ArrayListUnmanaged(Lit){};
        defer body.deinit(a);
        const has_body = is_question or ps.tok == .implies;
        if (ps.tok == .implies) ps.next();
        if (has_body) {
            while (true) {
                const lline = ps.tline;
                if (ps.tok == .kw_not) {
                    ps.next();
                    if (ps.tok != .ident) return ps.err("'not' is followed by a goal, found '{s}'", .{ps.found()});
                    try body.append(a, .{ .kind = .neg, .t = (try ps.term()).?, .line = lline });
                } else {
                    const l = (try ps.term()) orelse return ps.err("expected a goal, found '{s}'", .{ps.found()});
                    if (ps.tok == .op) {
                        const op = ps.op;
                        ps.next();
                        const r = (try ps.term()) orelse return ps.err("expected a term after the comparison, found '{s}'", .{ps.found()});
                        try body.append(a, .{ .kind = .cmp, .op = op, .l = l, .r = r, .line = lline });
                    } else {
                        const c = ps.cells.items[l];
                        if (c.kind == .v) return ps.err("a goal is a predicate, not an unknown", .{});
                        if (ps.d.nums.items[if (c.kind == .atom) c.a else c.a] != null) return ps.err("a goal is a predicate, not a number", .{});
                        try body.append(a, .{ .kind = .pos, .t = l, .line = lline });
                    }
                }
                if (ps.tok == .comma) {
                    ps.next();
                    continue;
                }
                break;
            }
        }
        if (is_question) {
            if (ps.tok == .dot) ps.next();
            if (ps.tok != .eof) return ps.err("a question ends after its goals, found '{s}'", .{ps.found()});
            // ?q(the named unknowns, in order of appearance)
            var named = std.ArrayListUnmanaged(u32){};
            defer named.deinit(a);
            for (ps.vnames.items, 0..) |n, vi| if (n[0] != '_') {
                try named.append(a, try ps.cell(.{ .kind = .v, .a = @intCast(vi) }));
            };
            ps.q_named = 0;
            // the named unknowns go first in var_names, as the answers list them
            for (ps.vnames.items) |n| {
                if (n[0] != '_') ps.q_named += 1;
            }
            head = try ps.funCell(try ps.d.intern("?q"), named.items);
            // reorder var_names so the named come first: their cells keep their numbers; record the order
            var order = std.ArrayListUnmanaged([]const u8){};
            defer order.deinit(a);
            for (ps.vnames.items) |n| if (n[0] != '_') try order.append(a, n);
            for (ps.vnames.items) |n| if (n[0] == '_') try order.append(a, n);
            // var numbers must follow the new order
            var remap = try a.alloc(u32, ps.vnames.items.len);
            defer a.free(remap);
            for (ps.vnames.items, 0..) |n, vi| {
                for (order.items, 0..) |m, oi| if (m.ptr == n.ptr) {
                    remap[vi] = @intCast(oi);
                };
            }
            for (ps.cells.items) |*c| if (c.kind == .v) {
                c.a = remap[c.a];
            };
            @memcpy(ps.vnames.items, order.items);
        } else {
            if (ps.tok != .dot) return ps.err("a clause ends with '.', found '{s}'", .{ps.found()});
            ps.next();
        }
        const end = if (ps.tok == .eof) ps.src.len else ps.i - ps.text.len;
        const names = try a.alloc([]const u8, ps.vnames.items.len);
        @memcpy(names, ps.vnames.items);
        ps.vnames.clearRetainingCapacity();
        try ps.out.clauses.append(a, .{
            .cells = try a.dupe(TCell, ps.cells.items),
            .args = try a.dupe(u32, ps.args.items),
            .head = head,
            .body = try body.toOwnedSlice(a),
            .nvars = @intCast(names.len),
            .var_names = names,
            .text = try a.dupe(u8, std.mem.trim(u8, ps.src[start..@max(start, end)], " \t\r\n")),
            .line = line,
        });
        return null;
    }
};

// ---------------------------------------------------------------- tests

const T = std.testing;

fn answersText(d: *Db, buf: *std.ArrayListUnmanaged(u8)) ![]const u8 {
    buf.clearRetainingCapacity();
    var lines = std.ArrayListUnmanaged([]u8){};
    defer {
        for (lines.items) |l| T.allocator.free(l);
        lines.deinit(T.allocator);
    }
    for (d.results.items) |r| {
        var one = std.ArrayListUnmanaged(u8){};
        for (r.items, 0..) |v, i| {
            if (i > 0) try one.appendSlice(T.allocator, " ");
            try one.appendSlice(T.allocator, d.q_vars.items[i]);
            try one.appendSlice(T.allocator, "=");
            try one.appendSlice(T.allocator, v);
        }
        try lines.append(T.allocator, try one.toOwnedSlice(T.allocator));
    }
    std.mem.sort([]u8, lines.items, {}, struct {
        fn lt(_: void, x: []u8, y: []u8) bool {
            return std.mem.order(u8, x, y) == .lt;
        }
    }.lt);
    for (lines.items) |l| {
        try buf.appendSlice(T.allocator, l);
        try buf.appendSlice(T.allocator, "; ");
    }
    return buf.items;
}

test "left recursion ends, and gives tier 1's closure" {
    const d = try Db.create(T.allocator);
    defer d.destroy();
    try T.expectEqual(Code.none, d.load(
        \\edge(a, b). edge(b, c). edge(c, a). edge(c, d).
        \\path(X, Y) :- edge(X, Y).
        \\path(X, Z) :- path(X, Y), edge(Y, Z).
    ));
    try T.expectEqual(Code.none, d.ask("path(a, X)"));
    var buf = std.ArrayListUnmanaged(u8){};
    defer buf.deinit(T.allocator);
    try T.expectEqualStrings("X=a; X=b; X=c; X=d; ", try answersText(d, &buf));
    try T.expectEqual(Code.none, d.ask("path(X, d)"));
    try T.expectEqualStrings("X=a; X=b; X=c; ", try answersText(d, &buf));
}

test "compound terms: append, every split of a list" {
    const d = try Db.create(T.allocator);
    defer d.destroy();
    try T.expectEqual(Code.none, d.load(
        \\append([], L, L).
        \\append([H | T], L, [H | R]) :- append(T, L, R).
    ));
    try T.expectEqual(Code.none, d.ask("append(X, Y, [a, b])"));
    var buf = std.ArrayListUnmanaged(u8){};
    defer buf.deinit(T.allocator);
    try T.expectEqualStrings("X=[] Y=[a, b]; X=[a, b] Y=[]; X=[a] Y=[b]; ", try answersText(d, &buf));
}

test "negation, comparisons and the runtime refusals" {
    const d = try Db.create(T.allocator);
    defer d.destroy();
    try T.expectEqual(Code.none, d.load(
        \\node(a). node(b). node(c). edge(a, b). age(a, 30). age(b, 40).
        \\linked(X) :- edge(X, _).
        \\alone(X) :- node(X), not linked(X).
        \\older(X, Y) :- age(X, A), age(Y, B), A > B.
        \\bad(X) :- not linked(X), node(X).
        \\sink(X) :- node(X), not edge(X, _).
        \\cmp(X) :- X < 3, node(X).
    ));
    var buf = std.ArrayListUnmanaged(u8){};
    defer buf.deinit(T.allocator);
    try T.expectEqual(Code.none, d.ask("alone(X)"));
    try T.expectEqualStrings("X=b; X=c; ", try answersText(d, &buf));
    try T.expectEqual(Code.none, d.ask("older(X, Y)"));
    try T.expectEqualStrings("X=b Y=a; ", try answersText(d, &buf));
    try T.expectEqual(Code.none, d.ask("sink(X)"));
    try T.expectEqualStrings("X=b; X=c; ", try answersText(d, &buf));
    try T.expectEqual(Code.flounder, d.ask("bad(X)"));
    try T.expectEqual(Code.unbound_comparison, d.ask("cmp(X)"));
}

test "the budgets stop an endless search, by name" {
    const d = try Db.create(T.allocator);
    defer d.destroy();
    try T.expectEqual(Code.none, d.load(
        \\#steps 5000. #depth 50.
        \\nat(z).
        \\nat(s(X)) :- nat(X).
    ));
    const c = d.ask("nat(X)");
    try T.expect(c == .step_budget or c == .depth_limit);
}

test "the court" {
    const cases = [_]struct { src: []const u8, code: Code }{
        .{ .src = "p(a). p(a, b).", .code = .arity },
        .{ .src = "p(X) :- q(X), not p(X).", .code = .negation_cycle },
        .{ .src = "#steps lots.", .code = .steps_unreadable },
        .{ .src = "#depth 0.", .code = .depth_unreadable },
        .{ .src = "p(a) :- .", .code = .syntax },
        .{ .src = "p([a, b).", .code = .syntax },
        .{ .src = "wide(a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15, a16, a17, a18, a19, a20, a21, a22, a23, a24, a25, a26, a27, a28, a29, a30, a31, a32, a33).", .code = .arity_limit },
    };
    for (cases) |cs| {
        const d = try Db.create(T.allocator);
        defer d.destroy();
        const got = d.load(cs.src);
        if (got != cs.code) {
            std.debug.print("case '{s}': got {s} ({s})\n", .{ cs.src, got.name(), d.errorText() });
            return error.TestUnexpectedResult;
        }
    }
}
