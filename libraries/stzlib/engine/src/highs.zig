//! stz_highs -- linear and integer programming: HiGHS 1.16.0, vendored (stzlib-logic R7, COMPASS-EXTERCODE-01 (c)).
//!
//! HiGHS stands BESIDE the engine's own simplex and branch-and-bound (optim.zig), never instead of them: it takes the
//! same dense model -- objective, bounds, integrality, a row-major matrix, a sense per row (-1 <=, 0 =, 1 >=) and the
//! right-hand sides -- so a model can be solved by both and the two answers compared.
//!
//! EVERY SOLUTION IS CHECKED before it is returned: each row's activity against its right-hand side, each variable
//! against its bounds, each integer variable against the nearest whole number, all within TOL scaled by the size of
//! the number compared. A solution that fails is reported as such (status 6), never as optimal.
//!
//! HiGHS runs with one thread (option `threads`, so it shares this machine), its output off, and a time limit when
//! one is given. Its shared "extras" library (the HIPO interior-point solver, which needs Apache-licensed METIS) is
//! not loaded: the extras API is linked statically without HIPO, so HiGHS offers no extras and loads no library.

const std = @import("std");
const Allocator = std.mem.Allocator;

const HighsInt = i32;
extern fn Highs_create() ?*anyopaque;
extern fn Highs_destroy(h: *anyopaque) void;
extern fn Highs_version() [*:0]const u8;
extern fn Highs_passMip(h: *anyopaque, num_col: HighsInt, num_row: HighsInt, num_nz: HighsInt, a_format: HighsInt, sense: HighsInt, offset: f64, col_cost: [*]const f64, col_lower: [*]const f64, col_upper: [*]const f64, row_lower: [*]const f64, row_upper: [*]const f64, a_start: [*]const HighsInt, a_index: [*]const HighsInt, a_value: [*]const f64, integrality: [*]const HighsInt) HighsInt;
extern fn Highs_run(h: *anyopaque) HighsInt;
extern fn Highs_getModelStatus(h: *const anyopaque) HighsInt;
extern fn Highs_getSolution(h: *const anyopaque, col_value: ?[*]f64, col_dual: ?[*]f64, row_value: ?[*]f64, row_dual: ?[*]f64) HighsInt;
extern fn Highs_getObjectiveValue(h: *const anyopaque) f64;
extern fn Highs_setBoolOptionValue(h: *anyopaque, option: [*:0]const u8, value: HighsInt) HighsInt;
extern fn Highs_setIntOptionValue(h: *anyopaque, option: [*:0]const u8, value: HighsInt) HighsInt;
extern fn Highs_setDoubleOptionValue(h: *anyopaque, option: [*:0]const u8, value: f64) HighsInt;
extern fn Highs_getIntInfoValue(h: *const anyopaque, info: [*:0]const u8, value: *HighsInt) HighsInt;
extern fn Highs_getInt64InfoValue(h: *const anyopaque, info: [*:0]const u8, value: *i64) HighsInt;
extern fn Highs_getInfinity(h: *const anyopaque) f64;

const FORMAT_ROWWISE: HighsInt = 2;
const SENSE_MIN: HighsInt = 1;
const SENSE_MAX: HighsInt = -1;
pub const TOL: f64 = 1e-6;

/// The same codes as optim.zig's, and two of HiGHS's own: 0 optimal, 1 unbounded, 2 infeasible, 3 a limit stopped
/// it (time or iterations), 4 refused (the model does not hold together), 6 a solution that failed its check.
pub const Status = enum(i32) { optimal = 0, unbounded = 1, infeasible = 2, limit = 3, refused = 4, check_failed = 6 };

pub const Result = struct {
    status: Status,
    objective: f64 = 0,
    iterations: i64 = 0, // simplex iterations
    nodes: i64 = 0, // branch-and-bound nodes
    worst: f64 = 0, // the largest violation the check found
    values: []f64 = &.{},
    highs_status: i32 = 0, // HiGHS's own model status, for the record
};

pub const Model = struct {
    n: usize,
    m: usize,
    obj: []const f64,
    maximize: bool,
    lb: []const f64,
    ub: []const f64, // std.math.inf for none
    is_int: []const bool,
    mat: []const f64, // m * n, row-major
    sense: []const i8, // -1 <=, 0 =, 1 >=
    rhs: []const f64,
};

fn scaled(x: f64) f64 {
    return TOL * (1 + @abs(x));
}

/// the largest violation of the model by x; 0 when x keeps every row, bound and integrality within tolerance
pub fn violation(m: Model, x: []const f64) f64 {
    var worst: f64 = 0;
    for (0..m.n) |j| {
        if (x[j] < m.lb[j] - scaled(m.lb[j])) worst = @max(worst, m.lb[j] - x[j]);
        if (!std.math.isInf(m.ub[j]) and x[j] > m.ub[j] + scaled(m.ub[j])) worst = @max(worst, x[j] - m.ub[j]);
        if (m.is_int[j] and @abs(x[j] - @round(x[j])) > scaled(x[j])) worst = @max(worst, @abs(x[j] - @round(x[j])));
    }
    for (0..m.m) |i| {
        var act: f64 = 0;
        for (0..m.n) |j| act += m.mat[i * m.n + j] * x[j];
        const r = m.rhs[i];
        const over = act - r;
        switch (m.sense[i]) {
            -1 => if (over > scaled(r)) {
                worst = @max(worst, over);
            },
            1 => if (-over > scaled(r)) {
                worst = @max(worst, -over);
            },
            else => if (@abs(over) > scaled(r)) {
                worst = @max(worst, @abs(over));
            },
        }
    }
    return worst;
}

/// Solves the model with HiGHS within `ms` milliseconds (0: no limit). The values are allocated with `a`.
pub fn solve(a: Allocator, m: Model, ms: u32) !Result {
    const h = Highs_create() orelse return error.OutOfMemory;
    defer Highs_destroy(h);
    _ = Highs_setBoolOptionValue(h, "output_flag", 0);
    _ = Highs_setIntOptionValue(h, "threads", 1);
    if (ms > 0) _ = Highs_setDoubleOptionValue(h, "time_limit", @as(f64, @floatFromInt(ms)) / 1000.0);
    const inf = Highs_getInfinity(h);
    // rows as HiGHS wants them: lower and upper bounds, and the matrix's nonzeros row by row
    const row_lo = try a.alloc(f64, m.m);
    defer a.free(row_lo);
    const row_up = try a.alloc(f64, m.m);
    defer a.free(row_up);
    for (0..m.m) |i| {
        row_lo[i] = if (m.sense[i] == -1) -inf else m.rhs[i];
        row_up[i] = if (m.sense[i] == 1) inf else m.rhs[i];
    }
    const col_up = try a.alloc(f64, m.n);
    defer a.free(col_up);
    const integ = try a.alloc(HighsInt, m.n);
    defer a.free(integ);
    for (0..m.n) |j| {
        col_up[j] = if (std.math.isInf(m.ub[j])) inf else m.ub[j];
        integ[j] = if (m.is_int[j]) 1 else 0;
    }
    const start = try a.alloc(HighsInt, m.m + 1);
    defer a.free(start);
    var index = std.ArrayListUnmanaged(HighsInt){};
    defer index.deinit(a);
    var value = std.ArrayListUnmanaged(f64){};
    defer value.deinit(a);
    for (0..m.m) |i| {
        start[i] = @intCast(index.items.len);
        for (0..m.n) |j| {
            const v = m.mat[i * m.n + j];
            if (v != 0) {
                try index.append(a, @intCast(j));
                try value.append(a, v);
            }
        }
    }
    start[m.m] = @intCast(index.items.len);
    // an empty matrix still needs valid pointers
    const one_i = [_]HighsInt{0};
    const one_f = [_]f64{0};
    const rc = Highs_passMip(h, @intCast(m.n), @intCast(m.m), @intCast(index.items.len), FORMAT_ROWWISE, if (m.maximize) SENSE_MAX else SENSE_MIN, 0, m.obj.ptr, m.lb.ptr, col_up.ptr, row_lo.ptr, row_up.ptr, start.ptr, if (index.items.len > 0) index.items.ptr else &one_i, if (value.items.len > 0) value.items.ptr else &one_f, integ.ptr);
    if (rc < 0) return .{ .status = .refused };
    _ = Highs_run(h);
    const ms_ = Highs_getModelStatus(h);
    var res = Result{ .status = switch (ms_) {
        7 => .optimal,
        8, 9 => .infeasible,
        10 => .unbounded,
        13, 14, 16, 17, 19 => .limit,
        else => .refused,
    }, .highs_status = ms_ };
    var it: HighsInt = 0;
    _ = Highs_getIntInfoValue(h, "simplex_iteration_count", &it);
    res.iterations = it;
    var nodes: i64 = 0;
    _ = Highs_getInt64InfoValue(h, "mip_node_count", &nodes);
    res.nodes = @max(nodes, 0);
    if (res.status == .optimal) {
        res.values = try a.alloc(f64, m.n);
        _ = Highs_getSolution(h, res.values.ptr, null, null, null);
        res.objective = Highs_getObjectiveValue(h);
        res.worst = violation(m, res.values);
        if (res.worst > 0) res.status = .check_failed;
    }
    return res;
}

pub fn version() []const u8 {
    return std.mem.span(Highs_version());
}
