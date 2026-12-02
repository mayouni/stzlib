//! The Ring-ABI bridge of stz_highs (HiGHS 1.16.0, stzlib-logic R7). Function prefix: StzEngineHighs*.
//! StzEngineHighsSolve takes the arguments StzEngineOptimSolve (the engine's own simplex) takes, so one model can be
//! handed to both.

const std = @import("std");
const highs = @import("highs.zig");
const R = @import("ring_api.zig");

const gpa = std.heap.c_allocator;
const rn = R.ring_vm_api_retnumber;

fn f64List(p: *anyopaque, n: c_int) ?[]f64 {
    const lst = R.gl(p, n) orelse return null;
    const len: usize = @intCast(R.ringListSize(lst));
    const out = gpa.alloc(f64, len) catch return null;
    for (0..len) |i| {
        const item = R.ring_list_getitem_gc(null, lst, @intCast(i + 1)) orelse {
            gpa.free(out);
            return null;
        };
        out[i] = R.ring_item_getnumber(item);
    }
    return out;
}

/// (obj, maximize, lb, ub, hasUb, int, mat (row-major m*n), sense (-1 <=, 0 =, 1 >=), rhs, n, m, ms) ->
/// [ status, objective, iterations, nodes, worst violation, HiGHS's own status, x1 .. xn ] -- status 0 optimal and
/// checked, 1 unbounded, 2 infeasible, 3 a limit stopped it, 4 refused, 6 the solution failed its check; 0 (a number)
/// when the arguments do not make a model
fn ring_Solve(p: *anyopaque) callconv(.c) void {
    const obj = f64List(p, 1) orelse return rn(p, 0);
    defer gpa.free(obj);
    const lb = f64List(p, 3) orelse return rn(p, 0);
    defer gpa.free(lb);
    const ubf = f64List(p, 4) orelse return rn(p, 0);
    defer gpa.free(ubf);
    const hasub = f64List(p, 5) orelse return rn(p, 0);
    defer gpa.free(hasub);
    const isint = f64List(p, 6) orelse return rn(p, 0);
    defer gpa.free(isint);
    const mat = f64List(p, 7) orelse return rn(p, 0);
    defer gpa.free(mat);
    const sensef = f64List(p, 8) orelse return rn(p, 0);
    defer gpa.free(sensef);
    const rhs = f64List(p, 9) orelse return rn(p, 0);
    defer gpa.free(rhs);
    const nf = R.ring_vm_api_getnumber(p, 10);
    const mf = R.ring_vm_api_getnumber(p, 11);
    if (!(nf >= 1) or !(mf >= 0) or nf > 1.0e6 or mf > 1.0e6) return rn(p, 0);
    const n: usize = @intFromFloat(nf);
    const m: usize = @intFromFloat(mf);
    if (obj.len != n or lb.len != n or ubf.len != n or hasub.len != n or isint.len != n or mat.len != m * n or sensef.len != m or rhs.len != m) return rn(p, 0);
    const ms_f = R.ring_vm_api_getnumber(p, 12);
    const ub = gpa.alloc(f64, n) catch return rn(p, 0);
    defer gpa.free(ub);
    const is_int = gpa.alloc(bool, n) catch return rn(p, 0);
    defer gpa.free(is_int);
    for (0..n) |j| {
        ub[j] = if (hasub[j] != 0) ubf[j] else std.math.inf(f64);
        is_int[j] = isint[j] != 0;
    }
    const sense = gpa.alloc(i8, m) catch return rn(p, 0);
    defer gpa.free(sense);
    for (0..m) |i| sense[i] = if (sensef[i] < 0) -1 else if (sensef[i] > 0) 1 else 0;
    const model = highs.Model{ .n = n, .m = m, .obj = obj, .maximize = R.ring_vm_api_getnumber(p, 2) != 0, .lb = lb, .ub = ub, .is_int = is_int, .mat = mat, .sense = sense, .rhs = rhs };
    const res = highs.solve(gpa, model, if (ms_f >= 1 and ms_f <= 4.0e9) @intFromFloat(ms_f) else 0) catch return rn(p, 0);
    defer if (res.values.len > 0) gpa.free(res.values);
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, @floatFromInt(@intFromEnum(res.status)));
    R.ring_list_adddouble(out, res.objective);
    R.ring_list_adddouble(out, @floatFromInt(res.iterations));
    R.ring_list_adddouble(out, @floatFromInt(res.nodes));
    R.ring_list_adddouble(out, res.worst);
    R.ring_list_adddouble(out, @floatFromInt(res.highs_status));
    for (res.values) |v| R.ring_list_adddouble(out, v);
    R.ring_vm_api_retlist(p, out);
}

// (obj, maximize, lb, ub, hasUb, int, mat, sense, rhs, n, m, [ x1 .. xn ]) -> the largest violation of the model by x,
// by the same check HiGHS's answers pass (0 within tolerance); -1 when the arguments do not make a model. It checks
// the engine's own simplex's answers with the same yardstick.
fn ring_Violation(p: *anyopaque) callconv(.c) void {
    const obj = f64List(p, 1) orelse return rn(p, -1);
    defer gpa.free(obj);
    const lb = f64List(p, 3) orelse return rn(p, -1);
    defer gpa.free(lb);
    const ubf = f64List(p, 4) orelse return rn(p, -1);
    defer gpa.free(ubf);
    const hasub = f64List(p, 5) orelse return rn(p, -1);
    defer gpa.free(hasub);
    const isint = f64List(p, 6) orelse return rn(p, -1);
    defer gpa.free(isint);
    const mat = f64List(p, 7) orelse return rn(p, -1);
    defer gpa.free(mat);
    const sensef = f64List(p, 8) orelse return rn(p, -1);
    defer gpa.free(sensef);
    const rhs = f64List(p, 9) orelse return rn(p, -1);
    defer gpa.free(rhs);
    const x = f64List(p, 12) orelse return rn(p, -1);
    defer gpa.free(x);
    const n: usize = @intFromFloat(@max(0, R.ring_vm_api_getnumber(p, 10)));
    const m: usize = @intFromFloat(@max(0, R.ring_vm_api_getnumber(p, 11)));
    if (n == 0 or obj.len != n or lb.len != n or ubf.len != n or hasub.len != n or isint.len != n or mat.len != m * n or sensef.len != m or rhs.len != m or x.len != n) return rn(p, -1);
    const ub = gpa.alloc(f64, n) catch return rn(p, -1);
    defer gpa.free(ub);
    const is_int = gpa.alloc(bool, n) catch return rn(p, -1);
    defer gpa.free(is_int);
    for (0..n) |j| {
        ub[j] = if (hasub[j] != 0) ubf[j] else std.math.inf(f64);
        is_int[j] = isint[j] != 0;
    }
    const sense = gpa.alloc(i8, m) catch return rn(p, -1);
    defer gpa.free(sense);
    for (0..m) |i| sense[i] = if (sensef[i] < 0) -1 else if (sensef[i] > 0) 1 else 0;
    rn(p, highs.violation(.{ .n = n, .m = m, .obj = obj, .maximize = false, .lb = lb, .ub = ub, .is_int = is_int, .mat = mat, .sense = sense, .rhs = rhs }, x));
}

fn ring_Version(p: *anyopaque) callconv(.c) void {
    const v = highs.version();
    R.ring_vm_api_retstring2(p, v.ptr, @intCast(v.len));
}

pub const regs = [_]R.Reg{
    .{ .name = "stzenginehighssolve", .func = &ring_Solve },
    .{ .name = "stzenginehighsviolation", .func = &ring_Violation },
    .{ .name = "stzenginehighsversion", .func = &ring_Version },
};

pub fn ringlib_init(pRingState: ?*anyopaque) callconv(.c) void {
    if (pRingState) |state| R.registerAll(state, &regs);
}
