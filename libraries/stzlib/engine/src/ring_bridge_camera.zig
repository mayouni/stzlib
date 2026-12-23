// ring_bridge_camera.zig -- the native names of camera.zig (stz_camera.dll, IM10).
//
// A camera is a number from the list, 0 the test camera; an open one is a gen-keyed handle. A refused call answers 0 or
// an empty text, and StzEngineCameraLastError() says why.

const cam = @import("camera.zig");
const R = @import("ring_api.zig");

const gn = R.ring_vm_api_getnumber;
const rn = R.ring_vm_api_retnumber;

fn id(p: *anyopaque, n: c_int) i64 {
    const v = gn(p, n);
    return if (v >= -1e15 and v <= 1e15) @intFromFloat(v) else -1;
}
fn u(p: *anyopaque, n: c_int) u32 {
    const v = gn(p, n);
    return if (v >= 0 and v <= 4e9) @intFromFloat(v) else 0;
}
fn retI(p: *anyopaque, v: i64) void {
    rn(p, @floatFromInt(v));
}
fn retBytes(p: *anyopaque, b: []const u8) void {
    R.ring_vm_api_retstring2(p, b.ptr, @intCast(b.len));
}

fn ring_Tier(p: *anyopaque) callconv(.c) void {
    retI(p, cam.tier());
}
fn ring_LastError(p: *anyopaque) callconv(.c) void {
    retBytes(p, cam.lastError());
}
fn ring_Refresh(p: *anyopaque) callconv(.c) void {
    retI(p, cam.refresh());
}
fn ring_Count(p: *anyopaque) callconv(.c) void {
    retI(p, cam.count());
}
fn ring_Name(p: *anyopaque) callconv(.c) void {
    retBytes(p, cam.nameOf(id(p, 1)));
}
fn ring_Id(p: *anyopaque) callconv(.c) void {
    retBytes(p, cam.idOf(id(p, 1)));
}
// (camera, width, height, frames per second) -> a handle: turns the camera on
fn ring_Open(p: *anyopaque) callconv(.c) void {
    retI(p, cam.open(id(p, 1), u(p, 2), u(p, 3), gn(p, 4)));
}
fn ring_Close(p: *anyopaque) callconv(.c) void {
    retI(p, cam.close(id(p, 1)));
}
fn ring_OpenCount(p: *anyopaque) callconv(.c) void {
    retI(p, cam.openCount());
}
// (handle, milliseconds) -> 1 when a frame not given before came in that time
fn ring_Grab(p: *anyopaque) callconv(.c) void {
    retI(p, cam.grab(id(p, 1), u(p, 2)));
}
// (handle) -> [ width, height, kind (1 RGB, 2 a JPEG file), epoch microseconds, 1 when stamped at capture, number, missed ]
fn ring_Frame(p: *anyopaque) callconv(.c) void {
    const l = R.ring_vm_api_newlist(p) orelse return rn(p, 0);
    if (cam.frame(id(p, 1))) |f| {
        const v = [_]f64{ @floatFromInt(f.w), @floatFromInt(f.h), @floatFromInt(f.kind), @round(f.time_ms * 1000), if (f.at_capture) 1 else 0, @floatFromInt(f.number), @floatFromInt(cam.missed(id(p, 1))) };
        for (v) |x| R.ring_list_adddouble(l, x);
    }
    R.ring_vm_api_retlist(p, l);
}
fn ring_FrameBytes(p: *anyopaque) callconv(.c) void {
    retBytes(p, if (cam.frame(id(p, 1))) |f| f.data.items else "");
}
// (handle) -> [ width, height, frames per second ] of the mode it runs in
fn ring_Mode(p: *anyopaque) callconv(.c) void {
    const l = R.ring_vm_api_newlist(p) orelse return rn(p, 0);
    if (cam.mode(id(p, 1))) |m| {
        R.ring_list_adddouble(l, @floatFromInt(m.w));
        R.ring_list_adddouble(l, @floatFromInt(m.h));
        R.ring_list_adddouble(l, m.fps);
    }
    R.ring_vm_api_retlist(p, l);
}
// (handle, setting) -> [ value, automatic, least, most, can be automatic, can be locked ], empty when it has none
fn ring_Setting(p: *anyopaque) callconv(.c) void {
    const l = R.ring_vm_api_newlist(p) orelse return rn(p, 0);
    if (cam.setting(id(p, 1), id(p, 2))) |s| {
        const v = [_]f64{ s.value, if (s.auto) 1 else 0, s.min, s.max, if (s.can_auto) 1 else 0, if (s.can_lock) 1 else 0 };
        for (v) |x| R.ring_list_adddouble(l, x);
    }
    R.ring_vm_api_retlist(p, l);
}
// (handle, setting, value, automatic)
fn ring_Set(p: *anyopaque) callconv(.c) void {
    retI(p, cam.set(id(p, 1), id(p, 2), gn(p, 3), gn(p, 4) != 0));
}

pub const regs = [_]R.Reg{
    .{ .name = "stzenginecameratier", .func = &ring_Tier },
    .{ .name = "stzenginecameralasterror", .func = &ring_LastError },
    .{ .name = "stzenginecamerarefresh", .func = &ring_Refresh },
    .{ .name = "stzenginecameracount", .func = &ring_Count },
    .{ .name = "stzenginecameraname", .func = &ring_Name },
    .{ .name = "stzenginecameraid", .func = &ring_Id },
    .{ .name = "stzenginecameraopen", .func = &ring_Open },
    .{ .name = "stzenginecameraclose", .func = &ring_Close },
    .{ .name = "stzenginecameraopencount", .func = &ring_OpenCount },
    .{ .name = "stzenginecameragrab", .func = &ring_Grab },
    .{ .name = "stzenginecameraframe", .func = &ring_Frame },
    .{ .name = "stzenginecameraframebytes", .func = &ring_FrameBytes },
    .{ .name = "stzenginecameramode", .func = &ring_Mode },
    .{ .name = "stzenginecamerasetting", .func = &ring_Setting },
    .{ .name = "stzenginecameraset", .func = &ring_Set },
};

pub fn registerAll(pState: *anyopaque) void {
    R.registerAll(pState, &regs);
}
