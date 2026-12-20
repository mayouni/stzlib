// RADAR-CUGEO-01 (a), 2026-12-20: what the engine's map math costs with no
// runtime crossing -- one projected point, and one containment test against a
// ring of 697 vertices (the size of Niger's largest admin-1 ring).
// Run from engine/:
//   zig run -OReleaseFast --dep gp -Mroot=tools/geo_cost_spike.zig -Mgp=src/geo_projection.zig
// Measured on this machine: forward 0.042 us a point; ringContains 1.95 us a
// call, 2.8 ns an edge. Through haro.exe the same work costs 0.64 us
// (stzGeoProjection.Project) and 6.19 us (StzEngineGeoRingContains): see
// base/test/graphics/geo_cost_probe.haro and SOFTANZA_GPU_PLAN.md.
const std = @import("std");
const gp = @import("gp");
pub fn main() !void {
    var ring: [697 * 2]f64 = undefined;
    for (0..697) |i| {
        const t = @as(f64, @floatFromInt(i)) / 697.0 * 2.0 * std.math.pi;
        ring[i * 2] = 8.0 + 6.0 * @cos(t);
        ring[i * 2 + 1] = 17.0 + 5.0 * @sin(t);
    }
    const n: usize = 200000;
    var hits: usize = 0;
    var timer = try std.time.Timer.start();
    for (0..n) |k| {
        const lon = @as(f64, @floatFromInt(k % 160)) / 10.0;
        const lat = 11.7 + @as(f64, @floatFromInt((k * 7) % 118)) / 10.0;
        if (gp.ringContains(&ring, lon, lat)) hits += 1;
    }
    const ns = timer.read();
    std.debug.print("ringContains 697 vertices: {d:.3} us per call, {d:.2} ns per edge, hits {d}\n", .{ @as(f64, @floatFromInt(ns)) / @as(f64, @floatFromInt(n)) / 1000.0, @as(f64, @floatFromInt(ns)) / @as(f64, @floatFromInt(n)) / 697.0, hits });
    var pr = gp.Projection{ .kind = .mercator };
    var sx: f64 = 0;
    timer.reset();
    for (0..1000000) |k| {
        const lon = @as(f64, @floatFromInt(k % 160)) / 10.0;
        const lat = 11.7 + @as(f64, @floatFromInt((k * 7) % 118)) / 10.0;
        if (gp.forward(&pr, lon, lat)) |q| sx += q[0];
    }
    const ns2 = timer.read();
    std.debug.print("forward: {d:.4} us per point (sum {d:.1})\n", .{ @as(f64, @floatFromInt(ns2)) / 1.0e6 / 1000.0, sx });
}
