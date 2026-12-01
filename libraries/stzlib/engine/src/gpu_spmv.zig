//! gpu_spmv.zig -- GB0's last op: the CSR sparse-dense product on the GPU
//! (SOFTANZA_GPU_PLAN.md, GB0; what the graph and neural desks asked for).
//!
//! y = A x, A a sparse matrix in CSR form: `rowptr` (nrows + 1 offsets, rowptr[0] = 0 and
//! rowptr[nrows] = nnz), `cols` (the column of every stored entry, 0-based) and `vals` (its value),
//! x a dense vector (or, with k > 1, a dense matrix of k columns, row-major) and y the answer. All
//! four index and value buffers are f32 like every buffer of the plane: the offsets and columns are
//! whole numbers, exact below 2^24, so nnz is limited to 16,777,216 and a larger one is refused by
//! name (TOO_LARGE), and so is a column beyond that.
//!
//! Two kernels, because the shape decides:
//!   scalar   one thread per output element, walking its row: no waste on short rows, the whole
//!            row on one thread for a long one. It is also the dense-matrix product (k >= 1), the
//!            k threads of a row being neighbours, so their reads of x's row are one coalesced run;
//!   vector   one workgroup per row (k = 1): its 256 threads stride the row's entries and a tree adds
//!            their partials in workgroup memory. Wasted on a row of five, the right one for a row of
//!            hundreds.
//!   lanes    T neighbouring threads per row (k = 1; T a power of two from 2 to 32), 256 / T rows a
//!            workgroup: the T lanes stride the row by T, so one step of theirs reads one run of the
//!            row, and a tree of log2 T steps adds their partials (GB0-SPMV-V2). For the middle rows,
//!            8 to 64 entries, where the scalar thread's reads are a row apart and the vector
//!            workgroup is mostly idle.
//! The variant is chosen by the mean row length (nnz / nrows) against two thresholds the guards measured
//! on this machine, or by the caller (1 scalar, 2 vector, 3 lanes). A sum adds in a fixed order per variant:
//! the scalar one left to right along the row, the vector one in a tree, so on whole numbers below
//! 2^24 both equal the loop's sum to the bit and on other data they differ in the last bits.
//!
//! The CSR is NOT validated: reading the offsets back to check them would cost more than the product
//! on a big matrix. A row pointer that is not non-decreasing, or a column past x, reads what the
//! device's bounds clamp gives, and nothing crashes; the answer is the caller's to trust.
//!
//! Binding contract, the ops family's: @binding(0) tile, @binding(1) params, @binding(2..) buffers in
//! call order; every kernel reads the tile uniform.

const std = @import("std");
const gpu = @import("gpu.zig");

const WG: usize = 256;
pub const MAX_NNZ: usize = 1 << 24;
pub const SCALAR: u32 = 1;
pub const VECTOR: u32 = 2;
pub const LANES: u32 = 3;
/// Where auto moves from one kernel to the next, by the mean row length, measured on the RTX 3050
/// (1,000,000 entries, gpu_spmv_lanes.haro, two runs 2026-11-23): one thread a row wins or ties below 4
/// entries (0.18-0.22 ms at 1 and 2); the lanes kernel wins from 4 to 512 (0.12-0.17 ms, against the
/// scalar kernel's 0.68-0.82 ms at 8 to 64 and the vector one's 0.37 at 64); from 1,024 the vector
/// kernel and 32 lanes tie within 0.02 ms, and a whole workgroup a row is the form for the longest.
/// Until 2026-11-23 auto knew only scalar and vector, and moved between them at 48.
pub const AUTO_LANES_MIN: usize = 4;
pub const AUTO_VECTOR_MIN: usize = 1024;

const PRELUDE =
    \\struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }
    \\@group(0) @binding(0) var<uniform> tile : StzTile;
    \\
;

const SpParams = extern struct { nrows: u32, k: u32, p1: u32, p2: u32 };

const WGSL_SCALAR = PRELUDE ++
    \\struct P { nrows : u32, k : u32, p1 : u32, p2 : u32 }
    \\@group(0) @binding(1) var<uniform> p : P;
    \\@group(0) @binding(2) var<storage, read> rp : array<f32>;
    \\@group(0) @binding(3) var<storage, read> cols : array<f32>;
    \\@group(0) @binding(4) var<storage, read> vals : array<f32>;
    \\@group(0) @binding(5) var<storage, read> x : array<f32>;
    \\@group(0) @binding(6) var<storage, read_write> y : array<f32>;
    \\@compute @workgroup_size(256)
    \\fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
    \\  let t = gid.x + tile.xoff * 256u;
    \\  if (t >= p.nrows * p.k) { return; }
    \\  let r = t / p.k;
    \\  let j = t % p.k;
    \\  let a = u32(rp[r]);
    \\  let b = u32(rp[r + 1u]);
    \\  var acc = 0.0;
    \\  for (var e = a; e < b; e = e + 1u) {
    \\    acc = acc + vals[e] * x[u32(cols[e]) * p.k + j];
    \\  }
    \\  y[t] = acc;
    \\}
;

const WGSL_VECTOR = PRELUDE ++
    \\struct P { nrows : u32, k : u32, p1 : u32, p2 : u32 }
    \\@group(0) @binding(1) var<uniform> p : P;
    \\@group(0) @binding(2) var<storage, read> rp : array<f32>;
    \\@group(0) @binding(3) var<storage, read> cols : array<f32>;
    \\@group(0) @binding(4) var<storage, read> vals : array<f32>;
    \\@group(0) @binding(5) var<storage, read> x : array<f32>;
    \\@group(0) @binding(6) var<storage, read_write> y : array<f32>;
    \\var<workgroup> sh : array<f32, 256>;
    \\@compute @workgroup_size(256)
    \\fn main(@builtin(local_invocation_id) lid : vec3<u32>,
    \\        @builtin(workgroup_id) wid : vec3<u32>) {
    \\  let l = lid.x;
    \\  let r = wid.x + tile.xoff;
    \\  let valid = r < p.nrows;
    \\  var a = 0u;
    \\  var b = 0u;
    \\  if (valid) {
    \\    a = u32(rp[r]);
    \\    b = u32(rp[r + 1u]);
    \\  }
    \\  var acc = 0.0;
    \\  for (var e = a + l; e < b; e = e + 256u) {
    \\    acc = acc + vals[e] * x[u32(cols[e])];
    \\  }
    \\  sh[l] = acc;
    \\  workgroupBarrier();
    \\  for (var s = 128u; s > 0u; s = s >> 1u) {
    \\    if (l < s) { sh[l] = sh[l] + sh[l + s]; }
    \\    workgroupBarrier();
    \\  }
    \\  if (l == 0u && valid) { y[r] = sh[0]; }
    \\}
;

const WGSL_LANES = PRELUDE ++
    \\struct P { nrows : u32, k : u32, t : u32, p2 : u32 }
    \\@group(0) @binding(1) var<uniform> p : P;
    \\@group(0) @binding(2) var<storage, read> rp : array<f32>;
    \\@group(0) @binding(3) var<storage, read> cols : array<f32>;
    \\@group(0) @binding(4) var<storage, read> vals : array<f32>;
    \\@group(0) @binding(5) var<storage, read> x : array<f32>;
    \\@group(0) @binding(6) var<storage, read_write> y : array<f32>;
    \\var<workgroup> sh : array<f32, 256>;
    \\@compute @workgroup_size(256)
    \\fn main(@builtin(local_invocation_id) lid : vec3<u32>,
    \\        @builtin(workgroup_id) wid : vec3<u32>) {
    \\  let l = lid.x;
    \\  let t = p.t;
    \\  let lane = l & (t - 1u);
    \\  let r = (wid.x + tile.xoff) * (256u / t) + l / t;
    \\  let valid = r < p.nrows;
    \\  var a = 0u;
    \\  var b = 0u;
    \\  var mine = valid;
    \\  if (valid) {
    \\    a = u32(rp[r]);
    \\    b = u32(rp[r + 1u]);
    \\    if (p.p2 > 0u && b - a >= p.p2) { mine = false; b = a; }
    \\  }
    \\  var acc = 0.0;
    \\  for (var e = a + lane; e < b; e = e + t) {
    \\    acc = acc + vals[e] * x[u32(cols[e])];
    \\  }
    \\  sh[l] = acc;
    \\  workgroupBarrier();
    \\  for (var s = t >> 1u; s > 0u; s = s >> 1u) {
    \\    if (lane < s) { sh[l] = sh[l] + sh[l + s]; }
    \\    workgroupBarrier();
    \\  }
    \\  if (lane == 0u && mine) { y[r] = sh[l]; }
    \\}
;

/// GB0-SPMV-V2b: the vector kernel over a LIST of rows -- workgroup w takes row list[w]. The long rows of a
/// power-law matrix, which the lanes kernel skips in the same product.
const WGSL_VECTOR_LIST = PRELUDE ++
    \\struct P { nrows : u32, k : u32, p1 : u32, p2 : u32 }
    \\@group(0) @binding(1) var<uniform> p : P;
    \\@group(0) @binding(2) var<storage, read> rp : array<f32>;
    \\@group(0) @binding(3) var<storage, read> cols : array<f32>;
    \\@group(0) @binding(4) var<storage, read> vals : array<f32>;
    \\@group(0) @binding(5) var<storage, read> x : array<f32>;
    \\@group(0) @binding(6) var<storage, read_write> y : array<f32>;
    \\@group(0) @binding(7) var<storage, read> list : array<f32>;
    \\var<workgroup> sh : array<f32, 256>;
    \\@compute @workgroup_size(256)
    \\fn main(@builtin(local_invocation_id) lid : vec3<u32>,
    \\        @builtin(workgroup_id) wid : vec3<u32>) {
    \\  let l = lid.x;
    \\  let w = wid.x + tile.xoff;
    \\  let valid = w < p.nrows;
    \\  var r = 0u;
    \\  var a = 0u;
    \\  var b = 0u;
    \\  if (valid) {
    \\    r = u32(list[w]);
    \\    a = u32(rp[r]);
    \\    b = u32(rp[r + 1u]);
    \\  }
    \\  var acc = 0.0;
    \\  for (var e = a + l; e < b; e = e + 256u) {
    \\    acc = acc + vals[e] * x[u32(cols[e])];
    \\  }
    \\  sh[l] = acc;
    \\  workgroupBarrier();
    \\  for (var s = 128u; s > 0u; s = s >> 1u) {
    \\    if (l < s) { sh[l] = sh[l] + sh[l + s]; }
    \\    workgroupBarrier();
    \\  }
    \\  if (l == 0u && valid) { y[r] = sh[0]; }
    \\}
;

/// The lanes a row the lanes kernel takes for a mean row length: the power of two at or below it,
/// from 2 to 32.
pub fn lanesFor(mean: usize) u32 {
    var t: u32 = 2;
    while (t < 32 and @as(usize, t) * 2 <= mean) t *= 2;
    return t;
}

fn ceilDiv(a: usize, b: usize) usize {
    return (a + b - 1) / b;
}

fn compile(text: []const u8) i64 {
    return gpu.stz_gpu_kernel_compile(text.ptr, @floatFromInt(text.len));
}

fn dispatchP(kernel: i64, params: anytype, bufs: []const i64, wx: usize) i32 {
    const bytes = std.mem.asBytes(params);
    return gpu.stz_gpu_dispatch_params(kernel, bytes.ptr, @floatFromInt(bytes.len), bufs.ptr, @intCast(bufs.len), @floatFromInt(wx), 1);
}

/// The variant `auto` picks for a matrix of nrows rows and nnz entries: 1 scalar, 2 vector, 3 lanes.
pub fn stz_gpu_spmv_variant_for(nrowsf: f64, nnzf: f64) callconv(.c) f64 {
    const nrows: usize = @intFromFloat(nrowsf);
    const nnz: usize = @intFromFloat(nnzf);
    if (nrows == 0) return SCALAR;
    const mean = nnz / nrows;
    if (mean >= AUTO_VECTOR_MIN) return VECTOR;
    if (mean >= AUTO_LANES_MIN) return LANES;
    return SCALAR;
}

fn checkBuf(id: i64, nbytes: usize) i32 {
    const sz = gpu.stz_gpu_buffer_size(id);
    if (sz < 0) return gpu.STALE;
    if (@as(f64, @floatFromInt(nbytes)) > sz) return gpu.BAD_ARG;
    return gpu.OK;
}

fn drive(rp: i64, cols: i64, vals: i64, x: i64, y: i64, nrows: usize, nnz: usize, k: usize, variant: u32, lanes: u32, skip: u32) i32 {
    if (gpu.stz_gpu_is_available() == 0) {
        gpu.countFallback();
        return gpu.FALLBACK;
    }
    if (nrows == 0 or nnz == 0 or k == 0) return gpu.BAD_ARG;
    if (nnz > MAX_NNZ) return gpu.TOO_LARGE;
    if (nrows * k > std.math.maxInt(u32)) return gpu.TOO_LARGE;
    const ids = [_]i64{ rp, cols, vals, x, y };
    for (ids, 0..) |a, i| {
        if (a == 0) return gpu.BAD_ARG;
        for (ids[i + 1 ..]) |b| {
            if (a == b) return gpu.BAD_ARG;
        }
    }
    var st = checkBuf(rp, (nrows + 1) * 4);
    if (st != gpu.OK) return st;
    st = checkBuf(cols, nnz * 4);
    if (st != gpu.OK) return st;
    st = checkBuf(vals, nnz * 4);
    if (st != gpu.OK) return st;
    st = checkBuf(x, 4);
    if (st != gpu.OK) return st;
    st = checkBuf(y, nrows * k * 4);
    if (st != gpu.OK) return st;

    if (variant == LANES) {
        const t: u32 = if (lanes != 0) lanes else lanesFor(nnz / nrows);
        const pl = SpParams{ .nrows = @intCast(nrows), .k = 1, .p1 = t, .p2 = skip };
        const kern = compile(WGSL_LANES);
        if (kern == 0) return gpu.GPU_ERROR;
        return dispatchP(kern, &pl, &.{ rp, cols, vals, x, y }, ceilDiv(nrows, WG / t));
    }
    const p = SpParams{ .nrows = @intCast(nrows), .k = @intCast(k), .p1 = 0, .p2 = 0 };
    if (variant == VECTOR) {
        const kern = compile(WGSL_VECTOR);
        if (kern == 0) return gpu.GPU_ERROR;
        return dispatchP(kern, &p, &.{ rp, cols, vals, x, y }, nrows);
    }
    const kern = compile(WGSL_SCALAR);
    if (kern == 0) return gpu.GPU_ERROR;
    return dispatchP(kern, &p, &.{ rp, cols, vals, x, y }, ceilDiv(nrows * k, WG));
}

/// y = A x for a CSR matrix, x a dense vector. variant 0 picks by the mean row length, 1 is the
/// scalar kernel, 2 the workgroup-per-row one, 3 the lanes one with T from the mean row length.
/// rowptr has nrows + 1 entries; cols and vals nnz.
pub fn stz_gpu_op_spmv(rp: i64, cols: i64, vals: i64, x: i64, y: i64, nrowsf: f64, nnzf: f64, variantf: f64) callconv(.c) i32 {
    if (variantf != 0 and variantf != 1 and variantf != 2 and variantf != 3) return gpu.BAD_ARG;
    const nrows: usize = @intFromFloat(nrowsf);
    const nnz: usize = @intFromFloat(nnzf);
    const v: u32 = if (variantf == 0) @intFromFloat(stz_gpu_spmv_variant_for(nrowsf, nnzf)) else @intFromFloat(variantf);
    return drive(rp, cols, vals, x, y, nrows, nnz, 1, v, 0, 0);
}

/// y = A x by the lanes kernel with T lanes a row, T one of 2, 4, 8, 16, 32: the form the guard
/// measures each T with (GB0-SPMV-V2).
pub fn stz_gpu_op_spmv_lanes(rp: i64, cols: i64, vals: i64, x: i64, y: i64, nrowsf: f64, nnzf: f64, tf: f64) callconv(.c) i32 {
    if (tf != 2 and tf != 4 and tf != 8 and tf != 16 and tf != 32) return gpu.BAD_ARG;
    return drive(rp, cols, vals, x, y, @intFromFloat(nrowsf), @intFromFloat(nnzf), 1, LANES, @intFromFloat(tf), 0);
}

/// GB0-SPMV-V2b: the rows of AUTO_VECTOR_MIN entries or more, for the binned product. A plan is made once
/// for a matrix and serves every product with it: it reads the nrows + 1 offsets back (one transfer, the
/// cost the product itself never pays) and, since it has them, refuses offsets that do not start at 0, end
/// at nnz and never decrease (BAD_ARG). It writes the long rows' indices (0-based, as f32) to `list`, which
/// must hold nnz / AUTO_VECTOR_MIN entries and at least one (no more rows can be that long), and answers
/// their number and the lanes the other rows take (lanesFor of their mean length).
pub fn stz_gpu_spmv_plan(rp: i64, list: i64, nrowsf: f64, nnzf: f64, out_long: *f64, out_lanes: *f64) callconv(.c) i32 {
    out_long.* = 0;
    out_lanes.* = 0;
    if (gpu.stz_gpu_is_available() == 0) {
        gpu.countFallback();
        return gpu.FALLBACK;
    }
    const nrows: usize = @intFromFloat(nrowsf);
    const nnz: usize = @intFromFloat(nnzf);
    if (nrows == 0 or nnz == 0 or rp == 0 or list == 0 or rp == list) return gpu.BAD_ARG;
    if (nnz > MAX_NNZ) return gpu.TOO_LARGE;
    const cap = @max(nnz / AUTO_VECTOR_MIN, 1);
    var st = checkBuf(rp, (nrows + 1) * 4);
    if (st != gpu.OK) return st;
    st = checkBuf(list, cap * 4);
    if (st != gpu.OK) return st;
    const alloc = std.heap.page_allocator;
    const offs = alloc.alloc(f32, nrows + 1) catch return gpu.GPU_ERROR;
    defer alloc.free(offs);
    st = gpu.stz_gpu_buffer_read(rp, @ptrCast(offs.ptr), @floatFromInt((nrows + 1) * 4));
    if (st != gpu.OK) return st;
    if (offs[0] != 0 or offs[nrows] != @as(f32, @floatFromInt(nnz))) return gpu.BAD_ARG;
    const rows = alloc.alloc(f32, cap) catch return gpu.GPU_ERROR;
    defer alloc.free(rows);
    var nlong: usize = 0;
    var long_nnz: usize = 0;
    for (0..nrows) |r| {
        if (!(offs[r + 1] >= offs[r])) return gpu.BAD_ARG; // a decrease, or a NaN
        const len: usize = @intFromFloat(offs[r + 1] - offs[r]);
        if (len >= AUTO_VECTOR_MIN) {
            if (nlong == cap) return gpu.BAD_ARG; // only offsets that pass nnz and come back can get here
            rows[nlong] = @floatFromInt(r);
            nlong += 1;
            long_nnz += len;
        }
    }
    if (nlong > 0) {
        st = gpu.stz_gpu_buffer_write(list, @ptrCast(rows.ptr), @floatFromInt(nlong * 4));
        if (st != gpu.OK) return st;
    }
    const short_rows = nrows - nlong;
    const mean: usize = if (short_rows == 0) 0 else (nnz - long_nnz) / short_rows;
    out_long.* = @floatFromInt(nlong);
    out_lanes.* = @floatFromInt(lanesFor(mean));
    return gpu.OK;
}

/// y = A x in two passes that write y directly, for a matrix whose row lengths are far apart (a power law):
/// the lanes kernel with `lanes` threads a row over every row SHORTER than AUTO_VECTOR_MIN, and the vector
/// kernel, a workgroup a row, over the `nlong` rows in `list` (both from stz_gpu_spmv_plan). With nlong 0
/// it is the lanes product. Measured on the RTX 3050 at about 1,000,000 entries (_probe_spmv_v2b, 2026-12-01):
/// Zipf rows 0.54 ms against auto's 5.11 and the best single kernel's 1.46; five huge rows among short ones
/// 0.39 against 6.36 and 1.77.
pub fn stz_gpu_op_spmv_binned(rp: i64, cols: i64, vals: i64, x: i64, y: i64, list: i64, nrowsf: f64, nnzf: f64, nlongf: f64, tf: f64) callconv(.c) i32 {
    if (tf != 2 and tf != 4 and tf != 8 and tf != 16 and tf != 32) return gpu.BAD_ARG;
    if (nlongf < 0 or nlongf != @floor(nlongf)) return gpu.BAD_ARG;
    const nrows: usize = @intFromFloat(nrowsf);
    const nnz: usize = @intFromFloat(nnzf);
    const nlong: usize = @intFromFloat(nlongf);
    if (nlong > nrows) return gpu.BAD_ARG;
    const t: u32 = @intFromFloat(tf);
    if (nlong > 0) {
        if (list == 0 or list == rp or list == cols or list == vals or list == x or list == y) return gpu.BAD_ARG;
        const stl = checkBuf(list, nlong * 4);
        if (stl != gpu.OK) return stl;
    }
    // the short rows: drive's checks, then the lanes kernel told to skip the long ones (only when there are
    // long rows to take them: with nlong 0 nothing is skipped, so no row is left unwritten)
    const skip: u32 = if (nlong > 0) @intCast(AUTO_VECTOR_MIN) else 0;
    const st = drive(rp, cols, vals, x, y, nrows, nnz, 1, LANES, t, skip);
    if (st != gpu.OK or nlong == 0) return st;
    // the long rows: a workgroup each, from the list
    const pv = SpParams{ .nrows = @intCast(nlong), .k = 1, .p1 = 0, .p2 = 0 };
    const kern = compile(WGSL_VECTOR_LIST);
    if (kern == 0) return gpu.GPU_ERROR;
    return dispatchP(kern, &pv, &.{ rp, cols, vals, x, y, list }, nlong);
}

/// Y = A X for a CSR matrix and a dense matrix of k columns (row-major, ncols rows): y is nrows x k.
pub fn stz_gpu_op_spmm(rp: i64, cols: i64, vals: i64, x: i64, y: i64, nrowsf: f64, nnzf: f64, kf: f64) callconv(.c) i32 {
    if (kf < 1 or kf != @floor(kf)) return gpu.BAD_ARG;
    return drive(rp, cols, vals, x, y, @intFromFloat(nrowsf), @intFromFloat(nnzf), @intFromFloat(kf), SCALAR, 0, 0);
}

test "the variant follows the mean row length" {
    try std.testing.expectEqual(@as(f64, 1), stz_gpu_spmv_variant_for(1000, 3000));
    try std.testing.expectEqual(@as(f64, 3), stz_gpu_spmv_variant_for(1000, 4000));
    try std.testing.expectEqual(@as(f64, 3), stz_gpu_spmv_variant_for(1000, 1023000));
    try std.testing.expectEqual(@as(f64, 2), stz_gpu_spmv_variant_for(1000, 1024000));
    try std.testing.expectEqual(@as(f64, 2), stz_gpu_spmv_variant_for(10, 20000));
    try std.testing.expectEqual(@as(f64, 1), stz_gpu_spmv_variant_for(0, 0));
}

test "the lanes follow the mean row length, 2 to 32" {
    try std.testing.expectEqual(@as(u32, 2), lanesFor(0));
    try std.testing.expectEqual(@as(u32, 2), lanesFor(3));
    try std.testing.expectEqual(@as(u32, 4), lanesFor(4));
    try std.testing.expectEqual(@as(u32, 8), lanesFor(15));
    try std.testing.expectEqual(@as(u32, 16), lanesFor(16));
    try std.testing.expectEqual(@as(u32, 32), lanesFor(64));
    try std.testing.expectEqual(@as(u32, 32), lanesFor(5000));
}
