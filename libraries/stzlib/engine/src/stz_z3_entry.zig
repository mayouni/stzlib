pub const z3 = @import("z3.zig");
pub const ring_bridge = @import("ring_bridge_z3.zig");

comptime {
    @export(&ring_bridge.ringlib_init, .{ .name = "ringlib_init" });
}

test {
    _ = z3;
}
