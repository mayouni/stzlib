//! stz_logic, tier 3 -- constraints over finite domains (stzlib-logic R5, COMPASS-EXTERCODE-01 (b)).
//!
//! A problem is variables, each with a finite set of whole numbers (its domain), and constraints over them:
//!   linear          a1*x1 + a2*x2 + ... OP c, with OP one of = != <= >= < >
//!   all different   no two of the listed variables take the same value
//! Solving answers a solution (a value for every variable), that there is none, or that the budget stopped it.
//!
//! Two methods, one answer:
//!   search  propagation removes the values no solution can take -- bounds reasoning on linear constraints, value
//!           removal and a pigeonhole count on all-different -- then a depth-first search tries the variable with
//!           the fewest values left, value by value, propagating after each choice
//!   SAT     the problem is encoded as clauses (one Boolean for each variable and value: the direct encoding) and
//!           solved by the vendored Kissat; all-different and linear constraints over one or two variables are
//!           encoded, and a wider linear constraint is refused for this method by name
//! `auto` takes SAT when every constraint can be encoded and the domains hold more than AUTO_SAT_VALUES values in
//! all, and search otherwise. EVERY solution, from either method, is checked against every constraint before it is
//! returned (LOGIC-FD-SOLUTION-WRONG otherwise).
//!
//! Refusals, named: LOGIC-FD-DOMAIN (an empty domain, or one wider than MAX_WIDTH), LOGIC-FD-VARIABLE (a variable
//! that does not exist), LOGIC-FD-CONSTRAINT (an unknown operator, or coefficients and variables that do not pair
//! up), LOGIC-FD-NOT-ENCODABLE (SAT asked for a linear constraint over more than two variables),
//! LOGIC-FD-SOLVED-ONCE (a constraint added after a solve), LOGIC-FD-SOLUTION-WRONG, LOGIC-NO-MEMORY.

const std = @import("std");
const Allocator = std.mem.Allocator;
const sat = @import("sat.zig");

pub const MAX_WIDTH: i64 = 65_536;
pub const MAX_VARS: usize = 1_000_000;
pub const AUTO_SAT_VALUES: u64 = 2_000;
pub const MAGIC: u64 = 0x5354_5a46_4400_0001; // "STZFD"

pub const Code = enum(u8) {
    none = 0,
    domain = 1,
    variable = 2,
    constraint = 3,
    not_encodable = 4,
    solved_once = 5,
    solution_wrong = 6,
    no_memory = 7,

    pub fn name(c: Code) []const u8 {
        return switch (c) {
            .none => "",
            .domain => "LOGIC-FD-DOMAIN",
            .variable => "LOGIC-FD-VARIABLE",
            .constraint => "LOGIC-FD-CONSTRAINT",
            .not_encodable => "LOGIC-FD-NOT-ENCODABLE",
            .solved_once => "LOGIC-FD-SOLVED-ONCE",
            .solution_wrong => "LOGIC-FD-SOLUTION-WRONG",
            .no_memory => "LOGIC-NO-MEMORY",
        };
    }
};

pub const Op = enum(u8) { eq, ne, le, ge, lt, gt };
pub const Method = enum(u8) { auto = 0, search = 1, sat = 2 };
pub const Status = enum(i32) { unsolved = -1, stopped = 0, solved = 10, none = 20 };

const Linear = struct { coefs: []i64, vars: []u32, op: Op, c: i64 };
const Constraint = union(enum) { linear: Linear, alldiff: []u32 };

/// a domain: the values base .. base + width - 1 that are still possible, one bit each
const Dom = struct {
    base: i64,
    width: u32,
    first: u32, // offset of the first word of this variable's bits in the store
};

const Stop = error{Stop};

pub const Problem = struct {
    magic: u64 = MAGIC,
    a: Allocator,
    doms: std.ArrayListUnmanaged(Dom) = .{},
    words: std.ArrayListUnmanaged(u64) = .{}, // every domain's bits, as given
    cons: std.ArrayListUnmanaged(Constraint) = .{},
    status: Status = .unsolved,
    solution: std.ArrayListUnmanaged(i64) = .{},
    checked: bool = false,
    method_used: Method = .auto,
    code: Code = .none,
    msg: std.ArrayListUnmanaged(u8) = .{},
    // figures of the last solve
    nodes: u64 = 0,
    propagations: u64 = 0,
    solutions_counted: u64 = 0,
    sat_vars: u64 = 0,
    sat_clauses: u64 = 0,
    solve_ns: u64 = 0,
    // the search
    node_budget: u64 = 0,
    deadline_ns: u64 = 0,
    timer: std.time.Timer = undefined,
    count_limit: u64 = 1,

    pub fn create(a: Allocator) ?*Problem {
        const p = a.create(Problem) catch return null;
        p.* = .{ .a = a };
        return p;
    }

    pub fn destroy(p: *Problem) void {
        for (p.cons.items) |c| switch (c) {
            .linear => |l| {
                p.a.free(l.coefs);
                p.a.free(l.vars);
            },
            .alldiff => |v| p.a.free(v),
        };
        p.cons.deinit(p.a);
        p.doms.deinit(p.a);
        p.words.deinit(p.a);
        p.solution.deinit(p.a);
        p.msg.deinit(p.a);
        p.magic = 0;
        p.a.destroy(p);
    }

    pub fn fail(p: *Problem, c: Code, comptime fmt: []const u8, args: anytype) Code {
        p.code = c;
        p.msg.clearRetainingCapacity();
        const w = p.msg.writer(p.a);
        w.print("{s}: ", .{c.name()}) catch {};
        w.print(fmt, args) catch {};
        return c;
    }

    pub fn errorText(p: *const Problem) []const u8 {
        return p.msg.items;
    }

    fn wordsOf(width: u32) u32 {
        return (width + 63) / 64;
    }

    /// a variable with the values lo .. hi; answers its number (from 1), or 0 with the reason
    pub fn addRange(p: *Problem, lo: i64, hi: i64) u32 {
        if (p.status != .unsolved) {
            _ = p.fail(.solved_once, "the problem was solved; make a new one", .{});
            return 0;
        }
        if (lo > hi) {
            _ = p.fail(.domain, "the domain {d} .. {d} is empty", .{ lo, hi });
            return 0;
        }
        if (hi - lo + 1 > MAX_WIDTH) {
            _ = p.fail(.domain, "the domain {d} .. {d} holds {d} values; a domain spans at most {d}", .{ lo, hi, hi - lo + 1, MAX_WIDTH });
            return 0;
        }
        if (p.doms.items.len >= MAX_VARS) {
            _ = p.fail(.domain, "a problem holds at most {d} variables", .{MAX_VARS});
            return 0;
        }
        const width: u32 = @intCast(hi - lo + 1);
        const first: u32 = @intCast(p.words.items.len);
        const nw = wordsOf(width);
        p.words.appendNTimes(p.a, ~@as(u64, 0), nw) catch {
            _ = p.fail(.no_memory, "out of memory", .{});
            return 0;
        };
        const rem = width % 64;
        if (rem != 0) p.words.items[first + nw - 1] = (@as(u64, 1) << @intCast(rem)) - 1;
        p.doms.append(p.a, .{ .base = lo, .width = width, .first = first }) catch {
            _ = p.fail(.no_memory, "out of memory", .{});
            return 0;
        };
        p.code = .none;
        return @intCast(p.doms.items.len);
    }

    /// a variable with exactly the listed values
    pub fn addValues(p: *Problem, values: []const i64) u32 {
        if (values.len == 0) {
            _ = p.fail(.domain, "a variable with no value has an empty domain", .{});
            return 0;
        }
        var lo = values[0];
        var hi = values[0];
        for (values) |v| {
            lo = @min(lo, v);
            hi = @max(hi, v);
        }
        const id = p.addRange(lo, hi);
        if (id == 0) return 0;
        const d = p.doms.items[id - 1];
        @memset(p.words.items[d.first .. d.first + wordsOf(d.width)], 0);
        for (values) |v| {
            const o: u32 = @intCast(v - lo);
            p.words.items[d.first + o / 64] |= @as(u64, 1) << @intCast(o % 64);
        }
        return id;
    }

    fn checkVars(p: *Problem, vars: []const u32) Code {
        for (vars, 0..) |v, i| if (v == 0 or v > p.doms.items.len)
            return p.fail(.variable, "variable {d} of the constraint, {d}, does not exist (there are {d})", .{ i + 1, v, p.doms.items.len });
        return .none;
    }

    pub fn addLinear(p: *Problem, coefs: []const i64, vars: []const u32, op: Op, c: i64) Code {
        p.code = .none;
        if (p.status != .unsolved) return p.fail(.solved_once, "the problem was solved; make a new one", .{});
        if (coefs.len != vars.len or vars.len == 0) return p.fail(.constraint, "{d} coefficients and {d} variables do not pair up", .{ coefs.len, vars.len });
        for (coefs) |k| if (k > 1_000_000_000 or k < -1_000_000_000) return p.fail(.constraint, "a coefficient, {d}, is past 10^9", .{k});
        if (p.checkVars(vars) != .none) return p.code;
        const cs = p.a.dupe(i64, coefs) catch return p.fail(.no_memory, "out of memory", .{});
        const vs = p.a.alloc(u32, vars.len) catch {
            p.a.free(cs);
            return p.fail(.no_memory, "out of memory", .{});
        };
        for (vars, 0..) |v, i| vs[i] = v - 1;
        p.cons.append(p.a, .{ .linear = .{ .coefs = cs, .vars = vs, .op = op, .c = c } }) catch return p.fail(.no_memory, "out of memory", .{});
        return .none;
    }

    pub fn addAllDifferent(p: *Problem, vars: []const u32) Code {
        p.code = .none;
        if (p.status != .unsolved) return p.fail(.solved_once, "the problem was solved; make a new one", .{});
        if (p.checkVars(vars) != .none) return p.code;
        const vs = p.a.alloc(u32, vars.len) catch return p.fail(.no_memory, "out of memory", .{});
        for (vars, 0..) |v, i| vs[i] = v - 1;
        p.cons.append(p.a, .{ .alldiff = vs }) catch return p.fail(.no_memory, "out of memory", .{});
        return .none;
    }

    // ---------------------------------------------------------------- checking a solution

    fn holds(p: *const Problem, values: []const i64) ?usize {
        for (p.cons.items, 0..) |c, ci| switch (c) {
            .linear => |l| {
                var s: i128 = 0;
                for (l.coefs, l.vars) |k, v| s += @as(i128, k) * values[v];
                const cc: i128 = l.c;
                const ok = switch (l.op) {
                    .eq => s == cc,
                    .ne => s != cc,
                    .le => s <= cc,
                    .ge => s >= cc,
                    .lt => s < cc,
                    .gt => s > cc,
                };
                if (!ok) return ci;
            },
            .alldiff => |vs| {
                for (vs, 0..) |x, i| for (vs[i + 1 ..]) |y| if (values[x] == values[y]) return ci;
            },
        };
        // every value inside its domain as given
        for (p.doms.items, 0..) |d, vi| {
            const o = values[vi] - d.base;
            if (o < 0 or o >= d.width) return p.cons.items.len;
            const u: u32 = @intCast(o);
            if (p.words.items[d.first + u / 64] & (@as(u64, 1) << @intCast(u % 64)) == 0) return p.cons.items.len;
        }
        return null;
    }

    fn accept(p: *Problem, values: []const i64) Code {
        if (p.holds(values)) |ci| {
            p.checked = false;
            if (ci == p.cons.items.len) return p.fail(.solution_wrong, "the solution puts a variable outside its domain", .{});
            return p.fail(.solution_wrong, "the solution breaks constraint {d}", .{ci + 1});
        }
        p.solution.clearRetainingCapacity();
        p.solution.appendSlice(p.a, values) catch return p.fail(.no_memory, "out of memory", .{});
        p.checked = true;
        return .none;
    }

    // ---------------------------------------------------------------- solving

    pub fn encodable(p: *const Problem) bool {
        for (p.cons.items) |c| switch (c) {
            .linear => |l| if (l.vars.len > 2) return false,
            .alldiff => {},
        };
        return true;
    }

    fn totalValues(p: *const Problem) u64 {
        var n: u64 = 0;
        for (p.doms.items) |d| n += d.width;
        return n;
    }

    /// Solves once. `count_limit` > 1 counts solutions with search (up to that many); the first one is kept.
    pub fn solve(p: *Problem, method: Method, node_budget: u64, ms: u32, count_limit: u64) Code {
        p.code = .none;
        if (p.status != .unsolved) return p.fail(.solved_once, "the problem was solved; make a new one", .{});
        p.timer = std.time.Timer.start() catch unreachable;
        defer p.solve_ns = p.timer.read();
        p.node_budget = node_budget;
        p.deadline_ns = @as(u64, ms) * std.time.ns_per_ms;
        p.count_limit = @max(1, count_limit);
        var m = method;
        if (m == .auto) m = if (p.encodable() and p.totalValues() > AUTO_SAT_VALUES and count_limit <= 1) .sat else .search;
        if (m == .sat and !p.encodable()) return p.fail(.not_encodable, "a linear constraint over more than two variables has no clauses in the direct encoding; solve it with search", .{});
        if (m == .sat and count_limit > 1) return p.fail(.not_encodable, "counting solutions is done by search", .{});
        p.method_used = m;
        return if (m == .sat) p.solveSat() else p.solveSearch();
    }

    // ---- search

    const Search = struct {
        p: *Problem,
        cur: []u64, // the domains as the search narrows them
        nw: usize,
        first_found: bool = false,
        values: []i64,
    };

    fn bitIs(words: []const u64, d: Dom, o: i64) bool {
        if (o < 0 or o >= d.width) return false;
        const u: u32 = @intCast(o);
        return words[d.first + u / 64] & (@as(u64, 1) << @intCast(u % 64)) != 0;
    }

    fn clearBit(words: []u64, d: Dom, o: i64) bool {
        if (o < 0 or o >= d.width) return false;
        const u: u32 = @intCast(o);
        const mask = @as(u64, 1) << @intCast(u % 64);
        if (words[d.first + u / 64] & mask == 0) return false;
        words[d.first + u / 64] &= ~mask;
        return true;
    }

    fn lowest(words: []const u64, d: Dom) ?i64 {
        var i: u32 = 0;
        const nw = wordsOf(d.width);
        while (i < nw) : (i += 1) {
            const w = words[d.first + i];
            if (w != 0) return d.base + @as(i64, i) * 64 + @ctz(w);
        }
        return null;
    }

    fn highest(words: []const u64, d: Dom) ?i64 {
        var i: u32 = wordsOf(d.width);
        while (i > 0) {
            i -= 1;
            const w = words[d.first + i];
            if (w != 0) return d.base + @as(i64, i) * 64 + 63 - @as(i64, @clz(w));
        }
        return null;
    }

    fn size(words: []const u64, d: Dom) u64 {
        var n: u64 = 0;
        for (words[d.first .. d.first + wordsOf(d.width)]) |w| n += @popCount(w);
        return n;
    }

    /// removes the values below lo; false when the domain empties
    fn keepAtLeast(words: []u64, d: Dom, lo: i64, changed: *bool) bool {
        var v = lowest(words, d) orelse return false;
        while (v < lo) {
            _ = clearBit(words, d, v - d.base);
            changed.* = true;
            v = lowest(words, d) orelse return false;
        }
        return true;
    }

    fn keepAtMost(words: []u64, d: Dom, hi: i64, changed: *bool) bool {
        var v = highest(words, d) orelse return false;
        while (v > hi) {
            _ = clearBit(words, d, v - d.base);
            changed.* = true;
            v = highest(words, d) orelse return false;
        }
        return true;
    }

    fn floorDiv(a: i128, b: i128) i128 {
        return @divFloor(a, b);
    }
    fn ceilDiv(a: i128, b: i128) i128 {
        return -@divFloor(-a, b);
    }

    /// sum of coefs*x <= c: tighten each variable's bounds; false on an empty domain
    fn propagateLe(words: []u64, doms: []const Dom, coefs: []const i64, vars: []const u32, c: i128, changed: *bool) bool {
        var smin: i128 = 0;
        for (coefs, vars) |k, v| {
            const d = doms[v];
            const lo = lowest(words, d) orelse return false;
            const hi = highest(words, d) orelse return false;
            smin += if (k >= 0) @as(i128, k) * lo else @as(i128, k) * hi;
        }
        if (smin > c) return false;
        for (coefs, vars) |k, v| {
            if (k == 0) continue;
            const d = doms[v];
            const lo = lowest(words, d).?;
            const hi = highest(words, d).?;
            const mine: i128 = if (k >= 0) @as(i128, k) * lo else @as(i128, k) * hi;
            const room = c - (smin - mine); // k*x <= room
            if (k > 0) {
                const bound = floorDiv(room, k);
                if (bound < hi) if (!keepAtMost(words, d, @intCast(@max(bound, d.base - 1)), changed)) return false;
            } else {
                const bound = ceilDiv(room, k); // x >= room / k (k < 0)
                if (bound > lo) if (!keepAtLeast(words, d, @intCast(@min(bound, d.base + d.width)), changed)) return false;
            }
        }
        return true;
    }

    fn propagate(s: *Search) bool {
        const p = s.p;
        const doms = p.doms.items;
        var changed = true;
        var negs: [64]i64 = undefined;
        while (changed) {
            changed = false;
            p.propagations += 1;
            for (p.cons.items) |c| switch (c) {
                .linear => |l| {
                    const cc: i128 = l.c;
                    switch (l.op) {
                        .le, .lt, .eq => {
                            const lim: i128 = if (l.op == .lt) cc - 1 else cc;
                            if (!propagateLe(s.cur, doms, l.coefs, l.vars, lim, &changed)) return false;
                        },
                        else => {},
                    }
                    switch (l.op) {
                        .ge, .gt, .eq => {
                            // sum >= c  <=>  sum of -coefs <= -c
                            const lim: i128 = if (l.op == .gt) -(cc + 1) else -cc;
                            if (l.coefs.len <= negs.len) {
                                for (l.coefs, 0..) |k, i| negs[i] = -k;
                                if (!propagateLe(s.cur, doms, negs[0..l.coefs.len], l.vars, lim, &changed)) return false;
                            } else {
                                const tmp = p.a.alloc(i64, l.coefs.len) catch return false;
                                defer p.a.free(tmp);
                                for (l.coefs, 0..) |k, i| tmp[i] = -k;
                                if (!propagateLe(s.cur, doms, tmp, l.vars, lim, &changed)) return false;
                            }
                        },
                        else => {},
                    }
                    if (l.op == .ne) {
                        // when every variable but one is fixed, the last loses the one value that makes the sum c
                        var open: ?usize = null;
                        var sum: i128 = 0;
                        var many = false;
                        for (l.coefs, l.vars, 0..) |k, v, i| {
                            const d = doms[v];
                            const lo = lowest(s.cur, d) orelse return false;
                            if (lo == highest(s.cur, d).?) {
                                sum += @as(i128, k) * lo;
                            } else if (open == null) open = i else many = true;
                        }
                        if (!many) {
                            if (open) |i| {
                                const k = l.coefs[i];
                                const rest = cc - sum;
                                if (k != 0 and @rem(rest, k) == 0) {
                                    const v = @divExact(rest, k);
                                    const d = doms[l.vars[i]];
                                    if (v >= d.base and v < d.base + d.width) {
                                        if (clearBit(s.cur, d, @intCast(v - d.base))) changed = true;
                                        if (lowest(s.cur, d) == null) return false;
                                    }
                                }
                            } else if (sum == cc) return false;
                        }
                    }
                },
                .alldiff => |vs| {
                    // a fixed variable's value leaves the others; two fixed on one value, or fewer values than
                    // variables in all, is a contradiction
                    for (vs) |x| {
                        const dx = doms[x];
                        const lo = lowest(s.cur, dx) orelse return false;
                        if (lo != highest(s.cur, dx).?) continue;
                        for (vs) |y| if (y != x) {
                            const dy = doms[y];
                            if (clearBit(s.cur, dy, lo - dy.base)) {
                                changed = true;
                                if (lowest(s.cur, dy) == null) return false;
                            }
                        };
                    }
                    var lo_all: i64 = std.math.maxInt(i64);
                    var hi_all: i64 = std.math.minInt(i64);
                    for (vs) |x| {
                        lo_all = @min(lo_all, lowest(s.cur, doms[x]).?);
                        hi_all = @max(hi_all, highest(s.cur, doms[x]).?);
                    }
                    if (hi_all - lo_all + 1 < vs.len) return false;
                },
            };
        }
        return true;
    }

    fn budgetLeft(p: *Problem) bool {
        if (p.node_budget > 0 and p.nodes >= p.node_budget) return false;
        if (p.deadline_ns > 0 and p.nodes % 256 == 0 and p.timer.read() >= p.deadline_ns) return false;
        return true;
    }

    fn dfs(s: *Search) (Stop || Allocator.Error)!void {
        const p = s.p;
        if (!budgetLeft(p)) return error.Stop;
        p.nodes += 1;
        if (!propagate(s)) return;
        // the open variable with the fewest values left
        var best: ?usize = null;
        var best_size: u64 = std.math.maxInt(u64);
        for (p.doms.items, 0..) |d, vi| {
            const n = size(s.cur, d);
            if (n > 1 and n < best_size) {
                best = vi;
                best_size = n;
            }
        }
        if (best == null) {
            for (p.doms.items, 0..) |d, vi| s.values[vi] = lowest(s.cur, d).?;
            p.solutions_counted += 1;
            if (!s.first_found) {
                s.first_found = true;
                if (p.accept(s.values) != .none) return error.Stop;
            }
            if (p.solutions_counted >= p.count_limit) return error.Stop;
            return;
        }
        const vi = best.?;
        const d = p.doms.items[vi];
        const saved = try p.a.dupe(u64, s.cur);
        defer p.a.free(saved);
        var v = lowest(saved, d);
        while (v) |val| {
            @memcpy(s.cur, saved);
            // the variable takes val
            @memset(s.cur[d.first .. d.first + wordsOf(d.width)], 0);
            const o: u32 = @intCast(val - d.base);
            s.cur[d.first + o / 64] = @as(u64, 1) << @intCast(o % 64);
            try dfs(s);
            // the next value of the saved domain
            var next: ?i64 = null;
            var w = val + 1;
            while (w < d.base + d.width) : (w += 1) if (bitIs(saved, d, w - d.base)) {
                next = w;
                break;
            };
            v = next;
        }
        @memcpy(s.cur, saved);
    }

    fn solveSearch(p: *Problem) Code {
        const cur = p.a.dupe(u64, p.words.items) catch return p.fail(.no_memory, "out of memory", .{});
        defer p.a.free(cur);
        const values = p.a.alloc(i64, p.doms.items.len) catch return p.fail(.no_memory, "out of memory", .{});
        defer p.a.free(values);
        var s = Search{ .p = p, .cur = cur, .nw = cur.len, .values = values };
        var stopped_by_budget = false;
        dfs(&s) catch |e| switch (e) {
            error.Stop => {
                if (p.code != .none) return p.code; // the check refused a solution
                stopped_by_budget = !(s.first_found and p.solutions_counted >= p.count_limit);
            },
            error.OutOfMemory => return p.fail(.no_memory, "out of memory", .{}),
        };
        if (s.first_found) {
            p.status = .solved;
        } else p.status = if (stopped_by_budget) .stopped else .none;
        // counting, stopped by its budget after the first solution: the count is a floor, and status says solved
        return .none;
    }

    // ---- SAT, the direct encoding

    fn solveSat(p: *Problem) Code {
        const s = sat.Sat.create(p.a) orelse return p.fail(.no_memory, "the SAT solver could not start", .{});
        defer s.destroy();
        // variable vi takes value base + o  <=>  Boolean first_lit[vi] + o (only the values in its domain)
        const first_lit = p.a.alloc(i64, p.doms.items.len) catch return p.fail(.no_memory, "out of memory", .{});
        defer p.a.free(first_lit);
        var next: i64 = 1;
        for (p.doms.items, 0..) |d, vi| {
            first_lit[vi] = next;
            next += d.width;
        }
        p.sat_vars = @intCast(next - 1);
        var cl = std.ArrayListUnmanaged(i64){};
        defer cl.deinit(p.a);
        const lit = struct {
            fn f(fl: []const i64, doms: []const Dom, vi: u32, value: i64) i64 {
                return fl[vi] + (value - doms[vi].base);
            }
        }.f;
        const doms = p.doms.items;
        // each variable takes exactly one of its values
        for (doms, 0..) |d, vi| {
            cl.clearRetainingCapacity();
            var o: u32 = 0;
            while (o < d.width) : (o += 1) {
                if (bitIs(p.words.items, d, o)) {
                    cl.append(p.a, first_lit[vi] + o) catch return p.fail(.no_memory, "out of memory", .{});
                } else if (p.addSat(s, &.{-(first_lit[vi] + o)}) != .none) return p.code;
            }
            if (p.addSat(s, cl.items) != .none) return p.code;
            for (cl.items, 0..) |x, i| for (cl.items[i + 1 ..]) |y| if (p.addSat(s, &.{ -x, -y }) != .none) return p.code;
        }
        for (p.cons.items) |c| switch (c) {
            .alldiff => |vs| {
                // each value is taken by at most one of the variables
                for (vs, 0..) |x, i| for (vs[i + 1 ..]) |y| {
                    const dx = doms[x];
                    var o: u32 = 0;
                    while (o < dx.width) : (o += 1) {
                        const val = dx.base + o;
                        if (!bitIs(p.words.items, dx, o) or !bitIs(p.words.items, doms[y], val - doms[y].base)) continue;
                        if (p.addSat(s, &.{ -lit(first_lit, doms, x, val), -lit(first_lit, doms, y, val) }) != .none) return p.code;
                    }
                };
            },
            .linear => |l| {
                // every value (pair) that breaks the constraint is forbidden
                if (l.vars.len == 1) {
                    const d = doms[l.vars[0]];
                    var o: u32 = 0;
                    while (o < d.width) : (o += 1) {
                        if (!bitIs(p.words.items, d, o)) continue;
                        const val = d.base + o;
                        if (!opHolds(l.op, @as(i128, l.coefs[0]) * val, l.c))
                            if (p.addSat(s, &.{-lit(first_lit, doms, l.vars[0], val)}) != .none) return p.code;
                    }
                } else {
                    const x = l.vars[0];
                    const y = l.vars[1];
                    const dx = doms[x];
                    const dy = doms[y];
                    var ox: u32 = 0;
                    while (ox < dx.width) : (ox += 1) {
                        if (!bitIs(p.words.items, dx, ox)) continue;
                        var oy: u32 = 0;
                        while (oy < dy.width) : (oy += 1) {
                            if (!bitIs(p.words.items, dy, oy)) continue;
                            const vx = dx.base + ox;
                            const vy = dy.base + oy;
                            const sum = @as(i128, l.coefs[0]) * vx + @as(i128, l.coefs[1]) * vy;
                            if (x == y) {
                                if (vx != vy) continue;
                                if (!opHolds(l.op, @as(i128, l.coefs[0] + l.coefs[1]) * vx, l.c))
                                    if (p.addSat(s, &.{-lit(first_lit, doms, x, vx)}) != .none) return p.code;
                                continue;
                            }
                            if (!opHolds(l.op, sum, l.c))
                                if (p.addSat(s, &.{ -lit(first_lit, doms, x, vx), -lit(first_lit, doms, y, vy) }) != .none) return p.code;
                        }
                    }
                }
            },
        };
        p.sat_clauses = s.nclauses;
        const conflicts: u32 = if (p.node_budget > 0) @intCast(@min(p.node_budget, std.math.maxInt(u32))) else 0;
        const left_ms: u32 = if (p.deadline_ns > 0) @intCast(@max(1, (p.deadline_ns -| p.timer.read()) / std.time.ns_per_ms)) else 0;
        if (s.solve(conflicts, left_ms) != .none) return p.fail(.solution_wrong, "{s}", .{s.errorText()});
        switch (s.status) {
            .sat => {
                const values = p.a.alloc(i64, doms.len) catch return p.fail(.no_memory, "out of memory", .{});
                defer p.a.free(values);
                for (doms, 0..) |d, vi| {
                    values[vi] = d.base;
                    var o: u32 = 0;
                    while (o < d.width) : (o += 1) if (s.value(first_lit[vi] + o) > 0) {
                        values[vi] = d.base + o;
                        break;
                    };
                }
                p.solutions_counted = 1;
                if (p.accept(values) != .none) return p.code;
                p.status = .solved;
            },
            .unsat => p.status = .none,
            else => p.status = .stopped,
        }
        return .none;
    }

    fn addSat(p: *Problem, s: *sat.Sat, clause: []const i64) Code {
        const c = s.addClause(clause);
        if (c != .none) return p.fail(.no_memory, "the encoding was refused: {s}", .{s.errorText()});
        return .none;
    }
};

fn opHolds(op: Op, s: i128, c: i64) bool {
    const cc: i128 = c;
    return switch (op) {
        .eq => s == cc,
        .ne => s != cc,
        .le => s <= cc,
        .ge => s >= cc,
        .lt => s < cc,
        .gt => s > cc,
    };
}

pub fn opOf(text: []const u8) ?Op {
    const pairs = [_]struct { t: []const u8, o: Op }{ .{ .t = "=", .o = .eq }, .{ .t = "!=", .o = .ne }, .{ .t = "<=", .o = .le }, .{ .t = ">=", .o = .ge }, .{ .t = "<", .o = .lt }, .{ .t = ">", .o = .gt } };
    for (pairs) |pr| if (std.mem.eql(u8, pr.t, text)) return pr.o;
    return null;
}

// ---------------------------------------------------------------- tests

const T = std.testing;

fn queens(p: *Problem, n: u32) !void {
    var q: [32]u32 = undefined;
    for (0..n) |i| q[i] = p.addRange(1, n);
    try T.expectEqual(Code.none, p.addAllDifferent(q[0..n]));
    for (0..n) |i| for (i + 1..n) |j| {
        const dist: i64 = @intCast(j - i);
        // |qi - qj| != j - i
        try T.expectEqual(Code.none, p.addLinear(&.{ 1, -1 }, &.{ q[i], q[j] }, .ne, dist));
        try T.expectEqual(Code.none, p.addLinear(&.{ 1, -1 }, &.{ q[i], q[j] }, .ne, -dist));
    };
}

test "8 queens: search counts 92, SAT finds one; 3 queens has none" {
    {
        const p = Problem.create(T.allocator).?;
        defer p.destroy();
        try queens(p, 8);
        try T.expectEqual(Code.none, p.solve(.search, 0, 0, 1000));
        try T.expectEqual(@as(u64, 92), p.solutions_counted);
        try T.expect(p.checked);
    }
    {
        const p = Problem.create(T.allocator).?;
        defer p.destroy();
        try queens(p, 8);
        try T.expectEqual(Code.none, p.solve(.sat, 0, 0, 1));
        try T.expectEqual(Status.solved, p.status);
        try T.expect(p.checked);
    }
    for ([_]Method{ .search, .sat }) |m| {
        const p = Problem.create(T.allocator).?;
        defer p.destroy();
        try queens(p, 3);
        try T.expectEqual(Code.none, p.solve(m, 0, 0, 1));
        try T.expectEqual(Status.none, p.status);
    }
}

test "SEND + MORE = MONEY by search; SAT refuses its wide sum by name" {
    const p = Problem.create(T.allocator).?;
    defer p.destroy();
    // S E N D M O R Y
    var v: [8]u32 = undefined;
    for (0..8) |i| v[i] = p.addRange(0, 9);
    try T.expectEqual(Code.none, p.addAllDifferent(&v));
    // 1000S + 100E + 10N + D + 1000M + 100O + 10R + E = 10000M + 1000O + 100N + 10E + Y
    try T.expectEqual(Code.none, p.addLinear(&.{ 1000, 91, -90, 1, -9000, -900, 10, -1 }, &v, .eq, 0));
    try T.expectEqual(Code.none, p.addLinear(&.{1}, &.{v[0]}, .ne, 0));
    try T.expectEqual(Code.none, p.addLinear(&.{1}, &.{v[4]}, .ne, 0));
    try T.expectEqual(Code.not_encodable, p.solve(.sat, 0, 0, 1));
    try T.expectEqual(Code.none, p.solve(.auto, 0, 0, 1));
    try T.expectEqual(Method.search, p.method_used);
    try T.expectEqual(Status.solved, p.status);
    try T.expectEqualSlices(i64, &.{ 9, 5, 6, 7, 1, 0, 8, 2 }, p.solution.items);
}

test "refusals" {
    const p = Problem.create(T.allocator).?;
    defer p.destroy();
    try T.expectEqual(@as(u32, 0), p.addRange(5, 4));
    try T.expectEqual(Code.domain, p.code);
    try T.expectEqual(@as(u32, 0), p.addRange(0, 100_000));
    const x = p.addRange(0, 3);
    try T.expectEqual(Code.variable, p.addAllDifferent(&.{ x, 7 }));
    try T.expectEqual(Code.constraint, p.addLinear(&.{ 1, 2 }, &.{x}, .eq, 0));
    try T.expectEqual(Code.none, p.solve(.search, 0, 0, 1));
    try T.expectEqual(Code.solved_once, p.addAllDifferent(&.{x}));
}

test "a node budget stops a search" {
    const p = Problem.create(T.allocator).?;
    defer p.destroy();
    try queens(p, 8);
    try T.expectEqual(Code.none, p.solve(.search, 5, 0, 1000));
    try T.expectEqual(Status.stopped, p.status);
}
