//! stz_logic's SAT solver: Kissat 4.0.4, vendored (stzlib-logic R3, COMPASS-EXTERCODE-01 (c)).
//!
//! A problem is clauses over numbered variables: a literal is +v (v true) or -v (v false), and a clause holds when
//! one of its literals does. Solve answers satisfiable with a model, unsatisfiable, or stopped by its budget -- a
//! number of conflicts (a count, the same on every machine) and a number of milliseconds.
//!
//! THE TIME BUDGET. Kissat 4.0.4 stores the callback kissat_set_terminate is given and never calls it (no call site
//! in its sources; found here, R3). What it polls is the flag kissat_terminate sets, made to be set from outside the
//! solve. So a watchdog thread waits for the deadline and calls kissat_terminate; the solve's return wakes it, and it
//! is joined before the answer is read. EVERY satisfiable answer is checked here, before it is returned, by evaluating every clause
//! under the model: the clauses are kept for that. An unsatisfiable answer cannot be checked that way; the guard
//! holds it on problems known to have no solution (pigeonhole).
//!
//! Refusals, named:
//!   LOGIC-SAT-LITERAL      a literal that is 0 inside a clause, or past the largest variable (2^28 - 1)
//!   LOGIC-SAT-BUDGET       the clauses would hold more than MAX_LITERALS literals
//!   LOGIC-SAT-SOLVED-ONCE  a clause added, or a solve asked, after the solve: Kissat solves a problem once
//!   LOGIC-SAT-MODEL-WRONG  the model Kissat returned leaves a clause false (never expected; it is checked)
//!   LOGIC-NO-MEMORY

const std = @import("std");
const Allocator = std.mem.Allocator;

const Kissat = opaque {};
extern fn kissat_init() ?*Kissat;
extern fn kissat_release(s: *Kissat) void;
extern fn kissat_add(s: *Kissat, lit: c_int) void;
extern fn kissat_solve(s: *Kissat) c_int;
extern fn kissat_value(s: *Kissat, lit: c_int) c_int;
extern fn kissat_terminate(s: *Kissat) void;
extern fn kissat_set_conflict_limit(s: *Kissat, limit: c_uint) void;
extern fn kissat_version() [*:0]const u8;

pub const MAX_VAR: i64 = (1 << 28) - 1;
pub const MAX_LITERALS: usize = 50_000_000;
pub const MAGIC: u64 = 0x5354_5a53_4154_0001; // "STZSAT" -- a handle of another kind is refused

pub const Code = enum(u8) {
    none = 0,
    literal = 1,
    budget = 2,
    solved_once = 3,
    model_wrong = 4,
    no_memory = 5,

    pub fn name(c: Code) []const u8 {
        return switch (c) {
            .none => "",
            .literal => "LOGIC-SAT-LITERAL",
            .budget => "LOGIC-SAT-BUDGET",
            .solved_once => "LOGIC-SAT-SOLVED-ONCE",
            .model_wrong => "LOGIC-SAT-MODEL-WRONG",
            .no_memory => "LOGIC-NO-MEMORY",
        };
    }
};

pub const Status = enum(i32) { unsolved = -1, stopped = 0, sat = 10, unsat = 20 };

pub const Sat = struct {
    magic: u64 = MAGIC,
    a: Allocator,
    k: *Kissat,
    lits: std.ArrayListUnmanaged(i32) = .{}, // every clause, each ended by 0, kept to check a model
    nvars: u32 = 0,
    nclauses: u64 = 0,
    status: Status = .unsolved,
    model: std.ArrayListUnmanaged(i8) = .{}, // model[v] = 1 or -1, v from 1
    checked: bool = false,
    code: Code = .none,
    msg: std.ArrayListUnmanaged(u8) = .{},
    // the time budget: a watchdog thread waits on `done` until the deadline
    timer: std.time.Timer = undefined,
    deadline_ns: u64 = 0,
    solve_ns: u64 = 0,
    done: std.Thread.ResetEvent = .{},
    timed_out: bool = false,

    pub fn create(a: Allocator) ?*Sat {
        const k = kissat_init() orelse return null;
        const s = a.create(Sat) catch {
            kissat_release(k);
            return null;
        };
        s.* = .{ .a = a, .k = k };
        return s;
    }

    pub fn destroy(s: *Sat) void {
        kissat_release(s.k);
        s.lits.deinit(s.a);
        s.model.deinit(s.a);
        s.msg.deinit(s.a);
        s.magic = 0;
        s.a.destroy(s);
    }

    fn fail(s: *Sat, c: Code, comptime fmt: []const u8, args: anytype) Code {
        s.code = c;
        s.msg.clearRetainingCapacity();
        const w = s.msg.writer(s.a);
        w.print("{s}: ", .{c.name()}) catch {};
        w.print(fmt, args) catch {};
        return c;
    }

    pub fn errorText(s: *const Sat) []const u8 {
        return s.msg.items;
    }

    /// One clause; an empty clause is allowed and makes the problem unsatisfiable.
    pub fn addClause(s: *Sat, clause: []const i64) Code {
        s.code = .none;
        if (s.status != .unsolved) return s.fail(.solved_once, "the problem was solved; Kissat solves a problem once -- make a new one", .{});
        for (clause, 0..) |l, i| {
            if (l == 0) return s.fail(.literal, "literal {d} of the clause is 0; 0 ends a clause and is no literal", .{i + 1});
            if (l > MAX_VAR or l < -MAX_VAR) return s.fail(.literal, "literal {d} of the clause, {d}, is past the largest variable, {d}", .{ i + 1, l, MAX_VAR });
        }
        if (s.lits.items.len + clause.len + 1 > MAX_LITERALS)
            return s.fail(.budget, "the clauses would hold more than {d} literals", .{MAX_LITERALS});
        s.lits.ensureUnusedCapacity(s.a, clause.len + 1) catch return s.fail(.no_memory, "out of memory", .{});
        for (clause) |l| {
            s.lits.appendAssumeCapacity(@intCast(l));
            const v: u32 = @intCast(@abs(l));
            if (v > s.nvars) s.nvars = v;
            kissat_add(s.k, @intCast(l));
        }
        s.lits.appendAssumeCapacity(0);
        kissat_add(s.k, 0);
        s.nclauses += 1;
        return .none;
    }

    fn watchdog(s: *Sat) void {
        s.done.timedWait(s.deadline_ns) catch {
            s.timed_out = true;
            kissat_terminate(s.k);
        };
    }

    /// Solves within a budget: at most `conflicts` conflicts and `ms` milliseconds (0: no limit of that kind).
    pub fn solve(s: *Sat, conflicts: u32, ms: u32) Code {
        s.code = .none;
        if (s.status != .unsolved) return s.fail(.solved_once, "the problem was solved; Kissat solves a problem once -- make a new one", .{});
        if (conflicts > 0) kissat_set_conflict_limit(s.k, conflicts);
        s.timer = std.time.Timer.start() catch unreachable;
        var dog: ?std.Thread = null;
        if (ms > 0) {
            s.deadline_ns = @as(u64, ms) * std.time.ns_per_ms;
            s.done.reset();
            dog = std.Thread.spawn(.{}, watchdog, .{s}) catch return s.fail(.no_memory, "the time budget's thread could not start", .{});
        }
        const r = kissat_solve(s.k);
        s.solve_ns = s.timer.read();
        if (dog) |t| {
            s.done.set();
            t.join();
        }
        switch (r) {
            10 => {
                s.status = .sat;
                s.model.resize(s.a, s.nvars + 1) catch return s.fail(.no_memory, "out of memory", .{});
                s.model.items[0] = 0;
                var v: u32 = 1;
                while (v <= s.nvars) : (v += 1) {
                    // an unconstrained variable may answer 0: it may take either value; it is read as true
                    const x = kissat_value(s.k, @intCast(v));
                    s.model.items[v] = if (x < 0) -1 else 1;
                }
                return s.check();
            },
            20 => s.status = .unsat,
            else => s.status = .stopped,
        }
        return .none;
    }

    /// Every clause holds under the model.
    fn check(s: *Sat) Code {
        var i: usize = 0;
        var nth: u64 = 0;
        while (i < s.lits.items.len) {
            nth += 1;
            var holds = false;
            while (s.lits.items[i] != 0) : (i += 1) {
                const l = s.lits.items[i];
                const v: usize = @intCast(@abs(l));
                if ((l > 0 and s.model.items[v] > 0) or (l < 0 and s.model.items[v] < 0)) holds = true;
            }
            i += 1;
            if (!holds) {
                s.checked = false;
                return s.fail(.model_wrong, "clause {d} is false under the model Kissat returned", .{nth});
            }
        }
        s.checked = true;
        return .none;
    }

    /// 1 when v is true in the model, -1 when false, 0 when there is no model or v is outside it.
    pub fn value(s: *const Sat, v: i64) i8 {
        if (s.status != .sat or v < 1 or v > s.nvars) return 0;
        return s.model.items[@intCast(v)];
    }
};

pub fn version() []const u8 {
    return std.mem.span(kissat_version());
}

// ---------------------------------------------------------------- tests

const T = std.testing;

fn pigeonhole(s: *Sat, holes: u32) !void {
    // pigeon p in hole h is variable (p - 1) * holes + h; holes + 1 pigeons
    const pigeons = holes + 1;
    var buf: [64]i64 = undefined;
    var p: u32 = 1;
    while (p <= pigeons) : (p += 1) {
        var h: u32 = 1;
        while (h <= holes) : (h += 1) buf[h - 1] = @intCast((p - 1) * holes + h);
        try T.expectEqual(Code.none, s.addClause(buf[0..holes]));
    }
    var h: u32 = 1;
    while (h <= holes) : (h += 1) {
        var p1: u32 = 1;
        while (p1 <= pigeons) : (p1 += 1) {
            var p2: u32 = p1 + 1;
            while (p2 <= pigeons) : (p2 += 1) {
                try T.expectEqual(Code.none, s.addClause(&.{ -@as(i64, @intCast((p1 - 1) * holes + h)), -@as(i64, @intCast((p2 - 1) * holes + h)) }));
            }
        }
    }
}

test "a satisfiable problem: the model is checked" {
    const s = Sat.create(T.allocator).?;
    defer s.destroy();
    try T.expectEqual(Code.none, s.addClause(&.{ 1, 2 }));
    try T.expectEqual(Code.none, s.addClause(&.{ -1, 2 }));
    try T.expectEqual(Code.none, s.addClause(&.{ 1, -2 }));
    try T.expectEqual(Code.none, s.solve(0, 0));
    try T.expectEqual(Status.sat, s.status);
    try T.expect(s.checked);
    try T.expectEqual(@as(i8, 1), s.value(1));
    try T.expectEqual(@as(i8, 1), s.value(2));
}

test "pigeonhole: 6 pigeons, 5 holes, no solution" {
    const s = Sat.create(T.allocator).?;
    defer s.destroy();
    try pigeonhole(s, 5);
    try T.expectEqual(Code.none, s.solve(0, 0));
    try T.expectEqual(Status.unsat, s.status);
}

test "a conflict budget stops a hard problem" {
    const s = Sat.create(T.allocator).?;
    defer s.destroy();
    try pigeonhole(s, 10);
    try T.expectEqual(Code.none, s.solve(100, 0));
    try T.expectEqual(Status.stopped, s.status);
}

test "a time budget stops a hard problem" {
    const s = Sat.create(T.allocator).?;
    defer s.destroy();
    try pigeonhole(s, 11);
    var t = try std.time.Timer.start();
    try T.expectEqual(Code.none, s.solve(0, 50));
    try T.expectEqual(Status.stopped, s.status);
    try T.expect(s.timed_out);
    try T.expect(t.read() < std.time.ns_per_s);
}

test "a time budget that is not reached changes nothing" {
    const s = Sat.create(T.allocator).?;
    defer s.destroy();
    try pigeonhole(s, 4);
    try T.expectEqual(Code.none, s.solve(0, 10_000));
    try T.expectEqual(Status.unsat, s.status);
    try T.expect(!s.timed_out);
}

test "refusals" {
    const s = Sat.create(T.allocator).?;
    defer s.destroy();
    try T.expectEqual(Code.literal, s.addClause(&.{ 1, 0, 2 }));
    try T.expectEqual(Code.literal, s.addClause(&.{MAX_VAR + 1}));
    try T.expectEqual(Code.none, s.addClause(&.{1}));
    try T.expectEqual(Code.none, s.solve(0, 0));
    try T.expectEqual(Code.solved_once, s.addClause(&.{2}));
    try T.expectEqual(Code.solved_once, s.solve(0, 0));
}

test "the empty clause: unsatisfiable" {
    const s = Sat.create(T.allocator).?;
    defer s.destroy();
    try T.expectEqual(Code.none, s.addClause(&.{}));
    try T.expectEqual(Code.none, s.solve(0, 0));
    try T.expectEqual(Status.unsat, s.status);
}
