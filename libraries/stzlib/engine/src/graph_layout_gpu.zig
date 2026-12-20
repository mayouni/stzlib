//! graph_layout_gpu.zig -- GS3: the force layout on the GPU, a silent route
//! beside graph_layout.force (SOFTANZA_GPU_PLAN.md, GS3 DECIDED BUILD).
//!
//! MEASURED 2026-12-20 on the RTX 3050, 160 rounds as stzGraphCanvas asks:
//! 1,000 nodes 224 ms on the processor against 29 ms here, 5,000 6.4 s
//! against 0.11 s, 10,000 24.2 s against 0.24 s. Below a few hundred nodes
//! the two are even, and the device's first start costs 224 to 299 ms.
//!
//! THE SAME ALGORITHM, NOT THE SAME BYTES. One thread a node accumulates its
//! forces in index order, as graph_layout.force does, with the same cooling
//! schedule computed by the same expression on the host. The GPU's division
//! and square root round differently from the processor's, and 160 rounds
//! carry that to a different arrangement of a large graph: equally good by
//! the measure the algorithm optimises (mean edge length within 0.8% at
//! every measured size), and the same bytes run after run on one card. So:
//!
//!   * a graph below the line never reaches the device and draws exactly as
//!     before; the line is counted with the cold start, and lower once this
//!     library's device is open;
//!   * a caller who needs the processor's bytes on every machine asks for it
//!     (mode 1), and the route is never taken;
//!   * any refusal -- no runtime, no device, a buffer refused, a failed
//!     dispatch -- answers false, the caller runs the processor, and the
//!     refusal is COUNTED.
//!
//! THE GRAPH LIBRARY'S DEVICE is this file's (one device per library, one owner).

const std = @import("std");
const gpu = @import("gpu.zig");

/// The node counts from which the device is used: COLD when this library's
/// device is not open yet (its start, 224-299 ms, is paid by this call), WARM
/// once it is. Measured 2026-12-20: cold, the GPU wins from about 1,500 nodes
/// (1,000: 224 ms against 29 + ~300; 2,000: 897 against 56 + ~300); warm, from
/// about 300 (200: 11.7 against 9.0 ms, within a run's noise). Settable.
var g_min_cold: usize = 1500;
var g_min_warm: usize = 300;

pub const C_RUNS_GPU = 0; // layouts served end to end by the device
pub const C_FALLBACK = 1; // eligible layouts the device could not serve
pub const C_ROUNDS_GPU = 2; // rounds dispatched on the device
var counters: [3]f64 = @splat(0);

const ST_UNKNOWN = 0;
const ST_OK = 1;
const ST_FAILED = 2;
var g_state: u8 = ST_UNKNOWN;
var g_runtime_path: [1024]u8 = undefined;
var g_runtime_path_len: usize = 0;
var g_kernel: i64 = 0;

pub fn stz_graph_gpu_runtime_path(path: [*]const u8, lenf: f64) callconv(.c) void {
    const len: usize = @intFromFloat(lenf);
    const n = @min(len, g_runtime_path.len - 1);
    @memcpy(g_runtime_path[0..n], path[0..n]);
    g_runtime_path[n] = 0;
    g_runtime_path_len = n;
}

pub fn setMinNodes(cold: f64, warm: f64) void {
    g_min_cold = @intFromFloat(@max(cold, 1));
    g_min_warm = @intFromFloat(@max(warm, 1));
}
pub fn minNodes(warm: bool) f64 {
    return @floatFromInt(if (warm) g_min_warm else g_min_cold);
}
pub fn counter(i: i32) f64 {
    if (i < 0 or i >= counters.len) return 0;
    return counters[@intCast(i)];
}
pub fn countersReset() void {
    counters = @splat(0);
}
/// 0 unknown (never asked), 1 open, 2 refused
pub fn state() f64 {
    return @floatFromInt(g_state);
}

fn ensureDevice() bool {
    if (g_state != ST_UNKNOWN) return g_state == ST_OK;
    g_state = ST_FAILED;
    if (g_runtime_path_len > 0) {
        const z: [*:0]const u8 = @ptrCast(&g_runtime_path[0]);
        if (gpu.stz_gpu_init(z) == 1) g_state = ST_OK;
    }
    return g_state == ST_OK;
}

/// Is a graph of n nodes over the line for the device, as things stand now?
pub fn wants(n: usize) bool {
    const line = if (g_state == ST_OK) g_min_warm else g_min_cold;
    if (g_state == ST_FAILED) return false;
    return n >= line;
}

// ---------------------------------------------------------------- the kernel

// graph_layout.force's round, one thread a node: repulsion from every node
// in INDEX ORDER, attraction along the node's edges in SLOT ORDER, the step
// capped by the temperature. No atomics, no shared memory, no reduction, so
// the order of the sums is the source's, not the scheduler's.
const WGSL_ROUND =
    \\struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }
    \\@group(0) @binding(0) var<uniform> tile : StzTile;
    \\struct P { n : u32, pad : u32, kk : f32, temp : f32 }
    \\@group(0) @binding(1) var<uniform> p : P;
    \\@group(0) @binding(2) var<storage, read> posIn : array<f32>;
    \\@group(0) @binding(3) var<storage, read_write> posOut : array<f32>;
    \\@group(0) @binding(4) var<storage, read> off : array<u32>;
    \\@group(0) @binding(5) var<storage, read> tgt : array<u32>;
    \\@compute @workgroup_size(64)
    \\fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
    \\  let i = gid.x + tile.xoff * 64u;
    \\  let n = p.n;
    \\  let kk = p.kk;
    \\  if (i >= n) { return; }
    \\  let px = posIn[i * 2u];
    \\  let py = posIn[i * 2u + 1u];
    \\  var dx = 0.0;
    \\  var dy = 0.0;
    \\  for (var j = 0u; j < n; j = j + 1u) {
    \\    if (j == i) { continue; }
    \\    let ox = px - posIn[j * 2u];
    \\    let oy = py - posIn[j * 2u + 1u];
    \\    var d2 = ox * ox + oy * oy;
    \\    if (d2 < 0.01) { d2 = 0.01; }
    \\    let f = (kk * kk) / d2;
    \\    dx = dx + ox * f;
    \\    dy = dy + oy * f;
    \\  }
    \\  let s = off[i];
    \\  let e = off[i + 1u];
    \\  for (var q = s; q < e; q = q + 1u) {
    \\    let j = tgt[q];
    \\    if (j >= n) { continue; }
    \\    let ox = posIn[j * 2u] - px;
    \\    let oy = posIn[j * 2u + 1u] - py;
    \\    let d = sqrt(ox * ox + oy * oy);
    \\    if (d > 0.0001) {
    \\      let f = d / kk;
    \\      dx = dx + ox * f;
    \\      dy = dy + oy * f;
    \\    }
    \\  }
    \\  let mag = sqrt(dx * dx + dy * dy);
    \\  var nx = px;
    \\  var ny = py;
    \\  if (mag > 0.0001) {
    \\    let capped = min(mag, p.temp);
    \\    nx = px + dx / mag * capped;
    \\    ny = py + dy / mag * capped;
    \\  }
    \\  posOut[i * 2u] = nx;
    \\  posOut[i * 2u + 1u] = ny;
    \\}
    \\
;

const Params = extern struct { n: u32, pad: u32, kk: f32, temp: f32 };

fn refuse() bool {
    counters[C_FALLBACK] += 1;
    return false;
}

/// Run graph_layout.force's rounds on the device: pos (2n floats, the seed)
/// is replaced by the layout. True when the device served the whole layout;
/// false when it did not, with pos untouched, so the caller runs the
/// processor from the same seed.
pub fn force(off: []const u32, src: []const u32, pos: []f32, iters: u32, k: f32) bool {
    const n = pos.len / 2;
    if (n == 0 or off.len < n + 1) return refuse();
    if (!ensureDevice()) return refuse();
    if (g_kernel == 0) {
        g_kernel = gpu.stz_gpu_kernel_compile(WGSL_ROUND.ptr, @floatFromInt(WGSL_ROUND.len));
        if (g_kernel == 0) return refuse();
    }
    const n_src = @max(src.len, 1);
    const ha = gpu.stz_gpu_buffer_new(@floatFromInt(n * 8));
    const hb = gpu.stz_gpu_buffer_new(@floatFromInt(n * 8));
    const ho = gpu.stz_gpu_buffer_new(@floatFromInt((n + 1) * 4));
    const ht = gpu.stz_gpu_buffer_new(@floatFromInt(n_src * 4));
    defer {
        if (ha != 0) _ = gpu.stz_gpu_buffer_free(ha);
        if (hb != 0) _ = gpu.stz_gpu_buffer_free(hb);
        if (ho != 0) _ = gpu.stz_gpu_buffer_free(ho);
        if (ht != 0) _ = gpu.stz_gpu_buffer_free(ht);
    }
    if (ha == 0 or hb == 0 or ho == 0 or ht == 0) return refuse();
    if (gpu.stz_gpu_buffer_write(ha, @ptrCast(pos.ptr), @floatFromInt(n * 8)) != gpu.OK) return refuse();
    if (gpu.stz_gpu_buffer_write(ho, @ptrCast(off.ptr), @floatFromInt((n + 1) * 4)) != gpu.OK) return refuse();
    if (src.len > 0) {
        if (gpu.stz_gpu_buffer_write(ht, @ptrCast(src.ptr), @floatFromInt(src.len * 4)) != gpu.OK) return refuse();
    }
    const wx: usize = (n + 63) / 64;
    var a = ha;
    var b = hb;
    _ = gpu.stz_gpu_batch_begin();
    var ok = true;
    var it: u32 = 0;
    while (ok and it < iters) : (it += 1) {
        // the processor's schedule, by the processor's expression
        const temp: f32 = 100.0 * std.math.pow(f32, 0.94, @floatFromInt(it));
        const prm = Params{ .n = @intCast(n), .pad = 0, .kk = k, .temp = temp };
        const bytes = std.mem.asBytes(&prm);
        const bufs = [_]i64{ a, b, ho, ht };
        ok = gpu.stz_gpu_dispatch_params(g_kernel, bytes.ptr, @floatFromInt(bytes.len), &bufs, 4, @floatFromInt(wx), 1) == gpu.OK;
        const t = a;
        a = b;
        b = t;
    }
    _ = gpu.stz_gpu_batch_end();
    if (!ok) return refuse();
    if (gpu.stz_gpu_sync() != gpu.OK) return refuse();
    // read into a scratch copy first, so a failed read leaves the seed for the processor
    const tmp = std.heap.c_allocator.alloc(f32, n * 2) catch return refuse();
    defer std.heap.c_allocator.free(tmp);
    if (gpu.stz_gpu_buffer_read(a, @ptrCast(tmp.ptr), @floatFromInt(n * 8)) != gpu.OK) return refuse();
    @memcpy(pos, tmp);
    counters[C_RUNS_GPU] += 1;
    counters[C_ROUNDS_GPU] += @floatFromInt(iters);
    return true;
}
