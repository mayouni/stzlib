pub const highs = @import("highs.zig");
pub const ring_bridge = @import("ring_bridge_highs.zig");

comptime {
    @export(&ring_bridge.ringlib_init, .{ .name = "ringlib_init" });
}

test {
    _ = highs;
}
