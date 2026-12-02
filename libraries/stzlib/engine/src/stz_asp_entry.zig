pub const asp = @import("asp.zig");
pub const ring_bridge = @import("ring_bridge_asp.zig");

comptime {
    @export(&ring_bridge.ringlib_init, .{ .name = "ringlib_init" });
}

test {
    _ = asp;
}
