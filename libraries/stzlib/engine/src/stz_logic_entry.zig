pub const logic = @import("logic.zig");
pub const ring_bridge = @import("ring_bridge_logic.zig");

comptime {
    @export(&logic.stz_logic_new, .{ .name = "stz_logic_new" });
    @export(&logic.stz_logic_free, .{ .name = "stz_logic_free" });
    @export(&logic.stz_logic_load, .{ .name = "stz_logic_load" });
    @export(&logic.stz_logic_check, .{ .name = "stz_logic_check" });
    @export(&logic.stz_logic_run, .{ .name = "stz_logic_run" });
    @export(&logic.stz_logic_set_budget, .{ .name = "stz_logic_set_budget" });
    @export(&logic.stz_logic_set_provenance, .{ .name = "stz_logic_set_provenance" });
    @export(&logic.stz_logic_count, .{ .name = "stz_logic_count" });
}

comptime {
    @export(&ring_bridge.ringlib_init, .{ .name = "ringlib_init" });
}

test {
    _ = logic;
    _ = @import("sat.zig");
    _ = @import("query.zig");
    _ = @import("fd.zig");
}
