//! The Ring-ABI bridge of stz_asp (clingo 5.8.3, stzlib-logic R6). Function prefix: StzEngineAsp*.

const std = @import("std");
const asp = @import("asp.zig");
const R = @import("ring_api.zig");

const gpa = std.heap.c_allocator;
const rn = R.ring_vm_api_retnumber;

fn aspOf(p: *anyopaque) ?*asp.Asp {
    const raw = R.getHandleOrRaise(p, 1, "answer set program") orelse return null;
    const s: *asp.Asp = @ptrCast(@alignCast(raw));
    if (s.magic != asp.MAGIC) {
        R.ring_vm_error(p, "This handle is not an answer set program.");
        return null;
    }
    return s;
}

fn str(p: *anyopaque, n: c_int) []const u8 {
    if (R.ring_vm_api_isstring(p, n) == 0) return "";
    const s = R.ring_vm_api_getstring(p, n);
    return s[0..R.ring_vm_api_getstringsize(p, n)];
}

fn retText(p: *anyopaque, s: []const u8) void {
    R.ring_vm_api_retstring2(p, s.ptr, @intCast(s.len));
}

// () -> a handle (0 when clingo could not start)
fn ring_New(p: *anyopaque) callconv(.c) void {
    R.retHandle(p, @ptrCast(asp.Asp.create(gpa)));
}

fn ring_Free(p: *anyopaque) callconv(.c) void {
    const s = aspOf(p) orelse return;
    R.releaseParam(p, 1);
    s.destroy();
}

// (h, text) -> 0 or the refusal's number
fn ring_Add(p: *anyopaque) callconv(.c) void {
    const s = aspOf(p) orelse return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(s.add(str(p, 2)))));
}

// (h, max answer sets (0: all), ms (0: no limit)) -> 10 answer sets found, 20 none exists, 0 stopped, -1 refused
fn ring_Solve(p: *anyopaque) callconv(.c) void {
    const s = aspOf(p) orelse return rn(p, -1);
    const m = R.ring_vm_api_getnumber(p, 2);
    const t = R.ring_vm_api_getnumber(p, 3);
    const c = s.solve(if (m >= 1) @intFromFloat(@min(m, 1.0e15)) else 0, if (t >= 1 and t <= 4.0e9) @intFromFloat(t) else 0);
    if (c != .none) return rn(p, -1);
    rn(p, @floatFromInt(@intFromEnum(s.status)));
}

// (h) -> the answer sets of the last solve: each a list of atoms as text, sorted
fn ring_AnswerSets(p: *anyopaque) callconv(.c) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    const s = aspOf(p) orelse return R.ring_vm_api_retlist(p, out);
    for (s.models.items) |m| {
        const row = R.ring_list_newlist(out) orelse break;
        for (m.items) |atom| R.ring_list_addstring2(row, atom.ptr, @intCast(atom.len));
    }
    R.ring_vm_api_retlist(p, out);
}

// (h, name) -> count exhausted status ns
fn ring_Stat(p: *anyopaque) callconv(.c) void {
    const s = aspOf(p) orelse return rn(p, -1);
    const n = str(p, 2);
    const eq = std.ascii.eqlIgnoreCase;
    var v: f64 = -1;
    if (eq(n, "count")) {
        v = @floatFromInt(s.models.items.len);
    } else if (eq(n, "exhausted")) {
        v = if (s.exhausted) 1 else 0;
    } else if (eq(n, "status")) {
        v = @floatFromInt(@intFromEnum(s.status));
    } else if (eq(n, "ns")) {
        v = @floatFromInt(s.solve_ns);
    }
    rn(p, v);
}

fn ring_Error(p: *anyopaque) callconv(.c) void {
    const s = aspOf(p) orelse return retText(p, "");
    retText(p, s.errorText());
}

fn ring_CodeName(p: *anyopaque) callconv(.c) void {
    const v = R.ring_vm_api_getnumber(p, 1);
    const max = @typeInfo(asp.Code).@"enum".fields.len;
    if (!(v >= 0) or v >= @as(f64, @floatFromInt(max))) return retText(p, "");
    retText(p, @as(asp.Code, @enumFromInt(@as(u8, @intFromFloat(v)))).name());
}

fn ring_Version(p: *anyopaque) callconv(.c) void {
    retText(p, asp.VERSION);
}

pub const regs = [_]R.Reg{
    .{ .name = "stzengineaspnew", .func = &ring_New },
    .{ .name = "stzengineaspfree", .func = &ring_Free },
    .{ .name = "stzengineaspadd", .func = &ring_Add },
    .{ .name = "stzengineaspsolve", .func = &ring_Solve },
    .{ .name = "stzengineaspanswersets", .func = &ring_AnswerSets },
    .{ .name = "stzengineaspstat", .func = &ring_Stat },
    .{ .name = "stzengineasperror", .func = &ring_Error },
    .{ .name = "stzengineaspcodename", .func = &ring_CodeName },
    .{ .name = "stzengineaspversion", .func = &ring_Version },
};

pub fn ringlib_init(pRingState: ?*anyopaque) callconv(.c) void {
    if (pRingState) |state| R.registerAll(state, &regs);
}
