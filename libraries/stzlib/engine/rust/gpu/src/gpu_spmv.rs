//! gpu_spmv.zig at stzlib 9f08c4dec, function for function (part F of GPU-SPLIT-01): the CSR sparse-dense product on
//! the device. y = A x, A in CSR form -- `rowptr` (nrows + 1 offsets, from 0 to nnz), `cols` (each stored entry's
//! column, from 0), `vals` -- all f32 buffers; x a dense vector, or with k > 1 a dense matrix of k columns, row-major,
//! and y nrows (x k) f32s. nnz at most 16,777,216 (TOO_LARGE past it). Three kernels: SCALAR (1, a thread an output,
//! left to right along the row; also the dense-matrix product), VECTOR (2, a workgroup a row, a tree of partials),
//! LANES (3, T = 2 to 32 neighbouring threads a row); `auto` (0) picks by the mean row length nnz / nrows: scalar
//! below 4, lanes from 4, vector from 1,024. The CSR is not validated by the products (the plan reads the offsets
//! back and refuses bad ones).
//!
//! Difference from the Zig column: a row count whose product with k, or with 4 bytes, passes usize answers
//! TOO_LARGE / BAD_ARG, where the Zig's arithmetic overflows and stops the host.

use crate::bridge_f::{WG, ceil_div, check_bytes, compile, dispatch_p, no_device, params, u32_of};
use crate::gpu;
use stz_gpucore::num::{cut_u32, cut_usize, f32_of, f64_of_usize};

pub const MAX_NNZ: usize = 1 << 24;
pub const SCALAR: u32 = 1;
pub const VECTOR: u32 = 2;
pub const LANES: u32 = 3;
/// Where auto moves from one kernel to the next, by the mean row length (measured on the RTX 3050, 2026-11-23).
pub const AUTO_LANES_MIN: usize = 4;
pub const AUTO_VECTOR_MIN: usize = 1024;

macro_rules! prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n"
    };
}

const WGSL_SCALAR: &str = concat!(
    prelude!(),
    r"struct P { nrows : u32, k : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> rp : array<f32>;
@group(0) @binding(3) var<storage, read> cols : array<f32>;
@group(0) @binding(4) var<storage, read> vals : array<f32>;
@group(0) @binding(5) var<storage, read> x : array<f32>;
@group(0) @binding(6) var<storage, read_write> y : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let t = gid.x + tile.xoff * 256u;
  if (t >= p.nrows * p.k) { return; }
  let r = t / p.k;
  let j = t % p.k;
  let a = u32(rp[r]);
  let b = u32(rp[r + 1u]);
  var acc = 0.0;
  for (var e = a; e < b; e = e + 1u) {
    acc = acc + vals[e] * x[u32(cols[e]) * p.k + j];
  }
  y[t] = acc;
}"
);

const WGSL_VECTOR: &str = concat!(
    prelude!(),
    r"struct P { nrows : u32, k : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> rp : array<f32>;
@group(0) @binding(3) var<storage, read> cols : array<f32>;
@group(0) @binding(4) var<storage, read> vals : array<f32>;
@group(0) @binding(5) var<storage, read> x : array<f32>;
@group(0) @binding(6) var<storage, read_write> y : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let l = lid.x;
  let r = wid.x + tile.xoff;
  let valid = r < p.nrows;
  var a = 0u;
  var b = 0u;
  if (valid) {
    a = u32(rp[r]);
    b = u32(rp[r + 1u]);
  }
  var acc = 0.0;
  for (var e = a + l; e < b; e = e + 256u) {
    acc = acc + vals[e] * x[u32(cols[e])];
  }
  sh[l] = acc;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (l < s) { sh[l] = sh[l] + sh[l + s]; }
    workgroupBarrier();
  }
  if (l == 0u && valid) { y[r] = sh[0]; }
}"
);

const WGSL_LANES: &str = concat!(
    prelude!(),
    r"struct P { nrows : u32, k : u32, t : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> rp : array<f32>;
@group(0) @binding(3) var<storage, read> cols : array<f32>;
@group(0) @binding(4) var<storage, read> vals : array<f32>;
@group(0) @binding(5) var<storage, read> x : array<f32>;
@group(0) @binding(6) var<storage, read_write> y : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let l = lid.x;
  let t = p.t;
  let lane = l & (t - 1u);
  let r = (wid.x + tile.xoff) * (256u / t) + l / t;
  let valid = r < p.nrows;
  var a = 0u;
  var b = 0u;
  var mine = valid;
  if (valid) {
    a = u32(rp[r]);
    b = u32(rp[r + 1u]);
    if (p.p2 > 0u && b - a >= p.p2) { mine = false; b = a; }
  }
  var acc = 0.0;
  for (var e = a + lane; e < b; e = e + t) {
    acc = acc + vals[e] * x[u32(cols[e])];
  }
  sh[l] = acc;
  workgroupBarrier();
  for (var s = t >> 1u; s > 0u; s = s >> 1u) {
    if (lane < s) { sh[l] = sh[l] + sh[l + s]; }
    workgroupBarrier();
  }
  if (lane == 0u && mine) { y[r] = sh[l]; }
}"
);

/// GB0-SPMV-V2b: the vector kernel over a LIST of rows -- workgroup w takes row list[w].
const WGSL_VECTOR_LIST: &str = concat!(
    prelude!(),
    r"struct P { nrows : u32, k : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> rp : array<f32>;
@group(0) @binding(3) var<storage, read> cols : array<f32>;
@group(0) @binding(4) var<storage, read> vals : array<f32>;
@group(0) @binding(5) var<storage, read> x : array<f32>;
@group(0) @binding(6) var<storage, read_write> y : array<f32>;
@group(0) @binding(7) var<storage, read> list : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let l = lid.x;
  let w = wid.x + tile.xoff;
  let valid = w < p.nrows;
  var r = 0u;
  var a = 0u;
  var b = 0u;
  if (valid) {
    r = u32(list[w]);
    a = u32(rp[r]);
    b = u32(rp[r + 1u]);
  }
  var acc = 0.0;
  for (var e = a + l; e < b; e = e + 256u) {
    acc = acc + vals[e] * x[u32(cols[e])];
  }
  sh[l] = acc;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (l < s) { sh[l] = sh[l] + sh[l + s]; }
    workgroupBarrier();
  }
  if (l == 0u && valid) { y[r] = sh[0]; }
}"
);

/// The lanes a row the lanes kernel takes for a mean row length: the power of two at or below it, from 2 to 32.
pub fn lanes_for(mean: usize) -> u32 {
    let mut t: u32 = 2;
    while t < 32 && usize::try_from(t * 2).unwrap_or(usize::MAX) <= mean {
        t *= 2;
    }
    t
}

/// stzenginegpuspmvvariantfor(nrows, nnz): the variant auto picks -- 1 scalar, 2 vector, 3 lanes; 1 for 0 rows.
pub fn stz_gpu_spmv_variant_for(nrowsf: f64, nnzf: f64) -> Result<f64, String> {
    let nrows = cut_usize(nrowsf, "the row count")?;
    let nnz = cut_usize(nnzf, "the entry count")?;
    Ok(f64::from(variant_for(nrows, nnz)))
}

fn variant_for(nrows: usize, nnz: usize) -> u32 {
    if nrows == 0 {
        return SCALAR;
    }
    let mean = nnz / nrows;
    if mean >= AUTO_VECTOR_MIN {
        VECTOR
    } else if mean >= AUTO_LANES_MIN {
        LANES
    } else {
        SCALAR
    }
}

/// check_bytes for `count` 4-byte items (BAD_ARG for a count whose bytes pass usize).
fn check_items(id: i64, count: Option<usize>) -> i32 {
    check_bytes(id, count.and_then(|c| c.checked_mul(4)))
}

#[allow(clippy::too_many_arguments)]
fn drive(rp: i64, cols: i64, vals: i64, x: i64, y: i64, nrows: usize, nnz: usize, k: usize, variant: u32, lanes: u32, skip: u32) -> i32 {
    if no_device() {
        return gpu::FALLBACK;
    }
    if nrows == 0 || nnz == 0 || k == 0 {
        return gpu::BAD_ARG;
    }
    if nnz > MAX_NNZ {
        return gpu::TOO_LARGE;
    }
    let outs = match nrows.checked_mul(k) {
        Some(v) if v <= usize::try_from(u32::MAX).unwrap_or(usize::MAX) => v,
        _ => return gpu::TOO_LARGE,
    };
    let ids = [rp, cols, vals, x, y];
    for (i, &a) in ids.iter().enumerate() {
        if a == 0 || ids[i + 1..].contains(&a) {
            return gpu::BAD_ARG;
        }
    }
    for (id, count) in [(rp, Some(nrows + 1)), (cols, Some(nnz)), (vals, Some(nnz)), (x, Some(1)), (y, Some(outs))] {
        let st = check_items(id, count);
        if st != gpu::OK {
            return st;
        }
    }
    if variant == LANES {
        let t = if lanes != 0 { lanes } else { lanes_for(nnz / nrows) };
        let pl = params([u32_of(nrows), 1, t, skip]);
        let kern = compile(WGSL_LANES);
        if kern == 0 {
            return gpu::GPU_ERROR;
        }
        let per_group = WG / usize::try_from(t).expect("2 to 32 lanes");
        return dispatch_p(kern, &pl, &[rp, cols, vals, x, y], ceil_div(nrows, per_group));
    }
    let p = params([u32_of(nrows), u32_of(k), 0, 0]);
    if variant == VECTOR {
        let kern = compile(WGSL_VECTOR);
        if kern == 0 {
            return gpu::GPU_ERROR;
        }
        return dispatch_p(kern, &p, &[rp, cols, vals, x, y], nrows);
    }
    let kern = compile(WGSL_SCALAR);
    if kern == 0 {
        return gpu::GPU_ERROR;
    }
    dispatch_p(kern, &p, &[rp, cols, vals, x, y], ceil_div(outs, WG))
}

/// stzenginegpuopspmv(rowptr, cols, vals, x, y, nrows, nnz, variant): y = A x; variant 0 auto, 1 scalar, 2 vector,
/// 3 lanes (T from the mean row length).
#[allow(clippy::too_many_arguments)]
pub fn stz_gpu_op_spmv(rp: i64, cols: i64, vals: i64, x: i64, y: i64, nrowsf: f64, nnzf: f64, variantf: f64) -> Result<i32, String> {
    if variantf != 0.0 && variantf != 1.0 && variantf != 2.0 && variantf != 3.0 {
        return Ok(gpu::BAD_ARG);
    }
    let nrows = cut_usize(nrowsf, "the row count")?;
    let nnz = cut_usize(nnzf, "the entry count")?;
    let v = if variantf == 0.0 { variant_for(nrows, nnz) } else { cut_u32(variantf, "the variant")? };
    Ok(drive(rp, cols, vals, x, y, nrows, nnz, 1, v, 0, 0))
}

/// stzenginegpuopspmvlanes(rowptr, cols, vals, x, y, nrows, nnz, t): y = A x by the lanes kernel, T one of 2, 4, 8,
/// 16, 32.
#[allow(clippy::too_many_arguments)]
pub fn stz_gpu_op_spmv_lanes(rp: i64, cols: i64, vals: i64, x: i64, y: i64, nrowsf: f64, nnzf: f64, tf: f64) -> Result<i32, String> {
    if ![2.0, 4.0, 8.0, 16.0, 32.0].contains(&tf) {
        return Ok(gpu::BAD_ARG);
    }
    let nrows = cut_usize(nrowsf, "the row count")?;
    let nnz = cut_usize(nnzf, "the entry count")?;
    let t = cut_u32(tf, "the lanes")?;
    Ok(drive(rp, cols, vals, x, y, nrows, nnz, 1, LANES, t, 0))
}

/// stzenginegpuspmvplan(rowptr, list, nrows, nnz): for the binned product -- reads the offsets back, refuses ones
/// that do not start at 0, end at nnz and never decrease (BAD_ARG), writes the rows of 1,024 entries or more (0-based,
/// as f32) to list (room for nnz / 1,024 and at least one), and answers (status, their number, the lanes the other
/// rows take).
pub fn stz_gpu_spmv_plan(rp: i64, list: i64, nrowsf: f64, nnzf: f64) -> Result<(i32, f64, f64), String> {
    if no_device() {
        return Ok((gpu::FALLBACK, 0.0, 0.0));
    }
    let nrows = cut_usize(nrowsf, "the row count")?;
    let nnz = cut_usize(nnzf, "the entry count")?;
    if nrows == 0 || nnz == 0 || rp == 0 || list == 0 || rp == list {
        return Ok((gpu::BAD_ARG, 0.0, 0.0));
    }
    if nnz > MAX_NNZ {
        return Ok((gpu::TOO_LARGE, 0.0, 0.0));
    }
    let cap = (nnz / AUTO_VECTOR_MIN).max(1);
    let Some(nbytes) = nrows.checked_add(1).and_then(|n| n.checked_mul(4)) else { return Ok((gpu::BAD_ARG, 0.0, 0.0)) };
    let mut st = check_bytes(rp, Some(nbytes));
    if st != gpu::OK {
        return Ok((st, 0.0, 0.0));
    }
    st = check_items(list, Some(cap));
    if st != gpu::OK {
        return Ok((st, 0.0, 0.0));
    }
    let (rst, bytes) = gpu::stz_gpu_buffer_read(rp, nbytes);
    if rst != gpu::OK {
        return Ok((rst, 0.0, 0.0));
    }
    let offs: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().expect("four bytes"))).collect();
    if offs[0] != 0.0 || offs[nrows] != f32_of(f64_of_usize(nnz)) {
        return Ok((gpu::BAD_ARG, 0.0, 0.0));
    }
    let mut rows: Vec<u8> = Vec::new();
    let mut nlong = 0;
    let mut long_nnz = 0;
    for r in 0..nrows {
        // a decrease, or a NaN
        if !(offs[r + 1] >= offs[r]) {
            return Ok((gpu::BAD_ARG, 0.0, 0.0));
        }
        let len = cut_usize(f64::from(offs[r + 1] - offs[r]), "a row's length")?;
        if len >= AUTO_VECTOR_MIN {
            if nlong == cap {
                // only offsets that pass nnz and come back can get here
                return Ok((gpu::BAD_ARG, 0.0, 0.0));
            }
            rows.extend_from_slice(&f32_of(f64_of_usize(r)).to_le_bytes());
            nlong += 1;
            long_nnz += len;
        }
    }
    if nlong > 0 {
        st = gpu::stz_gpu_buffer_write(list, &rows);
        if st != gpu::OK {
            return Ok((st, 0.0, 0.0));
        }
    }
    let short_rows = nrows - nlong;
    let mean = if short_rows == 0 { 0 } else { (nnz - long_nnz) / short_rows };
    Ok((gpu::OK, f64_of_usize(nlong), f64::from(lanes_for(mean))))
}

/// stzenginegpuopspmvbinned(rowptr, cols, vals, x, y, list, nrows, nnz, nlong, t): y = A x in two passes -- the lanes
/// kernel (T lanes) over the rows shorter than 1,024 entries, the vector kernel over the nlong rows of list (both from
/// spmvplan); with nlong 0 it is the lanes product.
#[allow(clippy::too_many_arguments)]
pub fn stz_gpu_op_spmv_binned(
    rp: i64,
    cols: i64,
    vals: i64,
    x: i64,
    y: i64,
    list: i64,
    nrowsf: f64,
    nnzf: f64,
    nlongf: f64,
    tf: f64,
) -> Result<i32, String> {
    if ![2.0, 4.0, 8.0, 16.0, 32.0].contains(&tf) {
        return Ok(gpu::BAD_ARG);
    }
    if nlongf < 0.0 || nlongf != nlongf.floor() {
        return Ok(gpu::BAD_ARG);
    }
    let nrows = cut_usize(nrowsf, "the row count")?;
    let nnz = cut_usize(nnzf, "the entry count")?;
    let nlong = cut_usize(nlongf, "the long rows' count")?;
    if nlong > nrows {
        return Ok(gpu::BAD_ARG);
    }
    let t = cut_u32(tf, "the lanes")?;
    if nlong > 0 {
        if list == 0 || [rp, cols, vals, x, y].contains(&list) {
            return Ok(gpu::BAD_ARG);
        }
        let stl = check_items(list, Some(nlong));
        if stl != gpu::OK {
            return Ok(stl);
        }
    }
    // the short rows: drive's checks, then the lanes kernel told to skip the long ones (only when there are long rows
    // to take them: with nlong 0 nothing is skipped, so no row is left unwritten)
    let skip = if nlong > 0 { u32_of(AUTO_VECTOR_MIN) } else { 0 };
    let st = drive(rp, cols, vals, x, y, nrows, nnz, 1, LANES, t, skip);
    if st != gpu::OK || nlong == 0 {
        return Ok(st);
    }
    // the long rows: a workgroup each, from the list
    let pv = params([u32_of(nlong), 1, 0, 0]);
    let kern = compile(WGSL_VECTOR_LIST);
    if kern == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    Ok(dispatch_p(kern, &pv, &[rp, cols, vals, x, y, list], nlong))
}

/// stzenginegpuopspmm(rowptr, cols, vals, x, y, nrows, nnz, k): Y = A X, X a dense matrix of k columns (row-major), y
/// nrows x k.
#[allow(clippy::too_many_arguments)]
pub fn stz_gpu_op_spmm(rp: i64, cols: i64, vals: i64, x: i64, y: i64, nrowsf: f64, nnzf: f64, kf: f64) -> Result<i32, String> {
    if kf < 1.0 || kf != kf.floor() {
        return Ok(gpu::BAD_ARG);
    }
    let nrows = cut_usize(nrowsf, "the row count")?;
    let nnz = cut_usize(nnzf, "the entry count")?;
    let k = cut_usize(kf, "the column count")?;
    Ok(drive(rp, cols, vals, x, y, nrows, nnz, k, SCALAR, 0, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    // the cases of gpu_spmv.zig's own tests
    #[test]
    fn the_variant_follows_the_mean_row_length() {
        assert_eq!(stz_gpu_spmv_variant_for(1000.0, 3000.0), Ok(1.0));
        assert_eq!(stz_gpu_spmv_variant_for(1000.0, 4000.0), Ok(3.0));
        assert_eq!(stz_gpu_spmv_variant_for(1000.0, 1023000.0), Ok(3.0));
        assert_eq!(stz_gpu_spmv_variant_for(1000.0, 1024000.0), Ok(2.0));
        assert_eq!(stz_gpu_spmv_variant_for(10.0, 20000.0), Ok(2.0));
        assert_eq!(stz_gpu_spmv_variant_for(0.0, 0.0), Ok(1.0));
    }

    #[test]
    fn the_lanes_follow_the_mean_row_length() {
        assert_eq!(lanes_for(0), 2);
        assert_eq!(lanes_for(3), 2);
        assert_eq!(lanes_for(4), 4);
        assert_eq!(lanes_for(15), 8);
        assert_eq!(lanes_for(16), 16);
        assert_eq!(lanes_for(64), 32);
        assert_eq!(lanes_for(5000), 32);
    }

    #[test]
    fn the_arguments_answered_before_the_device_is_asked() {
        assert_eq!(stz_gpu_op_spmv(1, 2, 3, 4, 5, 2.0, 2.0, 4.0), Ok(gpu::BAD_ARG));
        assert_eq!(stz_gpu_op_spmv(1, 2, 3, 4, 5, 2.0, 2.0, 1.0), Ok(gpu::FALLBACK));
        assert_eq!(stz_gpu_op_spmv_lanes(1, 2, 3, 4, 5, 2.0, 2.0, 3.0), Ok(gpu::BAD_ARG));
        assert_eq!(stz_gpu_op_spmv_binned(1, 2, 3, 4, 5, 6, 2.0, 2.0, 1.5, 2.0), Ok(gpu::BAD_ARG));
        assert_eq!(stz_gpu_op_spmv_binned(1, 2, 3, 4, 5, 6, 2.0, 2.0, 3.0, 2.0), Ok(gpu::BAD_ARG));
        // the list is looked at before the device: no live buffer is STALE
        assert_eq!(stz_gpu_op_spmv_binned(1, 2, 3, 4, 5, 6, 2.0, 2.0, 1.0, 2.0), Ok(gpu::STALE));
        assert_eq!(stz_gpu_op_spmm(1, 2, 3, 4, 5, 2.0, 2.0, 0.5), Ok(gpu::BAD_ARG));
        assert_eq!(stz_gpu_spmv_plan(1, 2, 2.0, 2.0), Ok((gpu::FALLBACK, 0.0, 0.0)));
    }
}
