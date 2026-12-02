//! The Ring-ABI bridge of stz_z3 (Z3 5.3.3, stzlib-logic R8). Function prefix: StzEngineZ3*.

const std = @import("std");
const z3 = @import("z3.zig");
const R = @import("ring_api.zig");

const gpa = std.heap.c_allocator;

fn str(p: *anyopaque, n: c_int) []const u8 {
    if (R.ring_vm_api_isstring(p, n) == 0) return "";
    const s = R.ring_vm_api_getstring(p, n);
    return s[0..R.ring_vm_api_getstringsize(p, n)];
}

fn retResult(p: *anyopaque, status: u8, text: []const u8, ms: u64) void {
    const out = R.ring_vm_api_newlist(p) orelse return;
    R.ring_list_adddouble(out, @floatFromInt(status));
    R.ring_list_addstring2(out, text.ptr, @intCast(text.len));
    R.ring_list_adddouble(out, @floatFromInt(ms));
    R.ring_vm_api_retlist(p, out);
}

fn budget(p: *anyopaque, n: c_int, most: f64) ?u32 {
    if (R.ring_vm_api_isnumber(p, n) == 0) return null;
    const v = R.ring_vm_api_getnumber(p, n);
    if (!(v >= 0) or v > most or v != @floor(v)) return null;
    return @intFromFloat(v);
}

// (script, ms, mb) -> [ status, text, ms ]: status 0 answered (text: Z3's output), 1 the time budget ran out,
// 2 LOGIC-SMT-ERROR (Z3's output and message), 3 refused before Z3 saw the script (text: the refusal)
fn ring_Eval(p: *anyopaque) callconv(.c) void {
    if (R.ring_vm_api_isstring(p, 1) == 0) {
        const t = "LOGIC-SMT-EMPTY: the script is not text";
        return retResult(p, 3, t, 0);
    }
    const ms = budget(p, 2, 86_400_000) orelse {
        const t = "LOGIC-SMT-BUDGET-UNREADABLE: the milliseconds are not a whole number from 0 to 86,400,000";
        return retResult(p, 3, t, 0);
    };
    const mb = budget(p, 3, 1_000_000) orelse {
        const t = "LOGIC-SMT-BUDGET-UNREADABLE: the megabytes are not a whole number from 0 to 1,000,000";
        return retResult(p, 3, t, 0);
    };
    const res = z3.eval(gpa, str(p, 1), ms, mb) catch {
        const t = "LOGIC-SMT-ERROR: out of memory before Z3 could start";
        return retResult(p, 2, t, 0);
    };
    defer gpa.free(res.text);
    retResult(p, @intFromEnum(res.status), res.text, res.ms);
}

fn ring_Version(p: *anyopaque) callconv(.c) void {
    var buf: [32]u8 = undefined;
    const v = z3.version(&buf);
    R.ring_vm_api_retstring2(p, v.ptr, @intCast(v.len));
}

pub const regs = [_]R.Reg{
    .{ .name = "stzenginez3eval", .func = &ring_Eval },
    .{ .name = "stzenginez3version", .func = &ring_Version },
};

pub fn ringlib_init(pRingState: ?*anyopaque) callconv(.c) void {
    if (pRingState) |state| R.registerAll(state, &regs);
}
