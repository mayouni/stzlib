//! gpu_scan.zig at stzlib 9f08c4dec, function for function (part F of GPU-SPLIT-01): the prefix scan on the device,
//! reduce-then-scan over blocks of 2,048 f32s (a group of 256 threads, eight chunks of 256), recursive in the middle.
//! `out[i] = in[0] + ... + in[i]` (mode 0, inclusive) or `in[0] + ... + in[i-1]` (mode 1, exclusive, out[0] = 0),
//! n f32s, never read back; `2 * levels - 1` dispatches in one batched submit, levels = 1 while one block holds the
//! data and one more each time the block totals overflow a block. On whole numbers below 2^24 the answer is the
//! sequential sum's, bit for bit; otherwise the fixed tree's order.
//!
//! The plan (its work buffers) is owned by the caller and freed once the batch is submitted: compaction and the sort
//! scan inside their own batches with it.

use crate::bridge_f::{ceil_div, compile, dispatch_p, free_buffer, new_buffer, no_device, params, u32_of};
use crate::gpu;
use stz_gpucore::num::{cut_u32, cut_usize, f64_of_usize};

const BLOCK: usize = 2048;
/// 2048^6 elements: past any buffer a device grants
const MAX_LEVELS: usize = 6;

macro_rules! prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n"
    };
}

// phase 1: a group sums its block of 2048; the total goes to totals[g]
const WGSL_SCAN_REDUCE: &str = concat!(
    prelude!(),
    r"struct P { n : u32, mode : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> src : array<f32>;
@group(0) @binding(3) var<storage, read_write> totals : array<f32>;
var<workgroup> a : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let l = lid.x;
  let g = wid.x + tile.xoff;
  let base = g * 2048u;
  var s = 0.0;
  for (var e = 0u; e < 8u; e = e + 1u) {
    let i = base + e * 256u + l;
    if (i < p.n) { s = s + src[i]; }
  }
  a[l] = s;
  workgroupBarrier();
  for (var h = 128u; h > 0u; h = h >> 1u) {
    if (l < h) { a[l] = a[l] + a[l + h]; }
    workgroupBarrier();
  }
  if (l == 0u) { totals[g] = a[0]; }
}"
);

// phases 2 and 3: a group scans its block chunk by chunk, from its offset (DOWN) or from 0 (the top level, one
// group), carrying the running total from chunk to chunk
macro_rules! scan_chunks {
    ($offs_binding:literal, $carry:literal) => {
        concat!(
            prelude!(),
            r"struct P { n : u32, mode : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> src : array<f32>;
@group(0) @binding(3) var<storage, read_write> dst : array<f32>;
",
            $offs_binding,
            r"var<workgroup> a : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let l = lid.x;
  let g = wid.x + tile.xoff;
  let base = g * 2048u;
",
            $carry,
            r"  for (var e = 0u; e < 8u; e = e + 1u) {
    let i = base + e * 256u + l;
    var x = 0.0;
    if (i < p.n) { x = src[i]; }
    a[l] = x;
    workgroupBarrier();
    for (var s = 1u; s < 256u; s = s << 1u) {
      var v = a[l];
      if (l >= s) { v = v + a[l - s]; }
      workgroupBarrier();
      a[l] = v;
      workgroupBarrier();
    }
    if (i < p.n) {
      if (p.mode == 1u) {
        if (l == 0u) { dst[i] = carry; } else { dst[i] = carry + a[l - 1u]; }
      } else {
        dst[i] = carry + a[l];
      }
    }
    let t = a[255];
    workgroupBarrier();
    carry = carry + t;
  }
}
"
        )
    };
}

const WGSL_SCAN_DOWN: &str = scan_chunks!("@group(0) @binding(4) var<storage, read> offs : array<f32>;\n", "  var carry = offs[g];\n");
const WGSL_SCAN_TOP: &str = scan_chunks!("", "  var carry = 0.0;\n");

/// The levels a scan of n elements takes: 1 while one group's block holds it, then one more for each time the block
/// totals themselves overflow a block.
pub fn levels_for(n: usize) -> usize {
    let mut lv = 1;
    let mut m = n;
    while m > BLOCK {
        m = ceil_div(m, BLOCK);
        lv += 1;
    }
    lv
}

/// stzenginegpuscandispatches(n): how many dispatches a scan of n elements makes -- a reduce pass at every level but
/// the top one, one scan at the top, and a down pass at every level but the top one; 0 for n = 0.
pub fn stz_gpu_scan_dispatches(nf: f64) -> Result<f64, String> {
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok(0.0);
    }
    Ok(f64_of_usize(2 * levels_for(n) - 1))
}

/// The work a scan needs besides its input and output: the block totals of every level but the top one, and the
/// scanned totals (each block's offset) of every level above the first. Freed when dropped -- after the caller's
/// batch is submitted.
pub(crate) struct Plan {
    lv: usize,
    sizes: [usize; MAX_LEVELS],
    totals: [i64; MAX_LEVELS],
    scanned: [i64; MAX_LEVELS],
    k_reduce: i64,
    k_down: i64,
    k_top: i64,
}

impl Plan {
    fn empty() -> Plan {
        Plan {
            lv: 0,
            sizes: [0; MAX_LEVELS],
            totals: [0; MAX_LEVELS],
            scanned: [0; MAX_LEVELS],
            k_reduce: 0,
            k_down: 0,
            k_top: 0,
        }
    }

    fn free(&mut self) {
        for l in 0..self.lv {
            free_buffer(self.totals[l]);
            free_buffer(self.scanned[l]);
            self.totals[l] = 0;
            self.scanned[l] = 0;
        }
    }
}

impl Drop for Plan {
    fn drop(&mut self) {
        self.free();
    }
}

/// Compile the three kernels and allocate the work buffers of a scan of n elements; on any failure the buffers
/// already made are freed and the status is the Err.
pub(crate) fn plan_new(n: usize) -> Result<Plan, i32> {
    let mut pl = Plan::empty();
    pl.k_reduce = compile(WGSL_SCAN_REDUCE);
    pl.k_down = compile(WGSL_SCAN_DOWN);
    pl.k_top = compile(WGSL_SCAN_TOP);
    if pl.k_reduce == 0 || pl.k_down == 0 || pl.k_top == 0 {
        return Err(gpu::GPU_ERROR);
    }
    let lv = levels_for(n);
    if lv > MAX_LEVELS {
        return Err(gpu::TOO_LARGE);
    }
    let mut m = n;
    for l in 0..lv {
        pl.sizes[l] = m;
        m = ceil_div(m, BLOCK);
    }
    pl.lv = lv;
    for l in 0..lv {
        let top = l == lv - 1;
        if !top {
            pl.totals[l] = new_buffer(ceil_div(pl.sizes[l], BLOCK) * 4);
        }
        if l > 0 {
            pl.scanned[l] = new_buffer(pl.sizes[l] * 4);
        }
        if (!top && pl.totals[l] == 0) || (l > 0 && pl.scanned[l] == 0) {
            let dead = gpu::stz_gpu_is_available() == 0;
            pl.free();
            return Err(if dead { gpu::FALLBACK } else { gpu::TOO_LARGE });
        }
    }
    Ok(pl)
}

fn scan_params(n: usize, mode: u32) -> [u8; 16] {
    params([u32_of(n), mode, 0, 0])
}

/// Record (dispatch) the scan of `input` into `out`. The caller owns the batch and the plan.
pub(crate) fn record(pl: &Plan, input: i64, out: i64, mode: u32) -> i32 {
    let lv = pl.lv;
    let mut st = gpu::OK;
    // up: a reduce at every level but the top, the totals of one level the input of the next
    let mut l = 0;
    while st == gpu::OK && l + 1 < lv {
        let src = if l == 0 { input } else { pl.totals[l - 1] };
        st = dispatch_p(pl.k_reduce, &scan_params(pl.sizes[l], 0), &[src, pl.totals[l]], ceil_div(pl.sizes[l], BLOCK));
        l += 1;
    }
    // the top level, one group: the input itself when it fits a block, else the last totals, scanned exclusive so
    // that each entry is its block's offset
    if st == gpu::OK {
        let t = lv - 1;
        let src = if t == 0 { input } else { pl.totals[t - 1] };
        let dst = if t == 0 { out } else { pl.scanned[t] };
        let md = if t == 0 { mode } else { 1 };
        st = dispatch_p(pl.k_top, &scan_params(pl.sizes[t], md), &[src, dst], 1);
    }
    // down: every level but the top scans its blocks from the offsets one level up
    let mut u = lv - 1;
    while st == gpu::OK && u > 0 {
        u -= 1;
        let src = if u == 0 { input } else { pl.totals[u - 1] };
        let dst = if u == 0 { out } else { pl.scanned[u] };
        let md = if u == 0 { mode } else { 1 };
        st = dispatch_p(pl.k_down, &scan_params(pl.sizes[u], md), &[src, dst, pl.scanned[u + 1]], ceil_div(pl.sizes[u], BLOCK));
    }
    st
}

/// stzenginegpuopscan(in, out, n, mode): out = the running total of in over n f32s; mode 0 inclusive, 1 exclusive;
/// in and out distinct buffers of at least n f32s. OK / FALLBACK (no device) / STALE / BAD_ARG / TOO_LARGE /
/// GPU_ERROR.
pub fn stz_gpu_op_scan(input: i64, out: i64, nf: f64, modef: f64) -> Result<i32, String> {
    if no_device() {
        return Ok(gpu::FALLBACK);
    }
    let n = cut_usize(nf, "the count")?;
    if n == 0 || n > usize::try_from(u32::MAX).unwrap_or(usize::MAX) {
        return Ok(gpu::BAD_ARG);
    }
    if modef != 0.0 && modef != 1.0 {
        return Ok(gpu::BAD_ARG);
    }
    if input == out {
        return Ok(gpu::BAD_ARG);
    }
    let sz_in = gpu::stz_gpu_buffer_size(input);
    let sz_out = gpu::stz_gpu_buffer_size(out);
    if sz_in < 0.0 || sz_out < 0.0 {
        return Ok(gpu::STALE);
    }
    let bytes = f64_of_usize(n * 4);
    if bytes > sz_in || bytes > sz_out {
        return Ok(gpu::BAD_ARG);
    }
    let pl = match plan_new(n) {
        Ok(pl) => pl,
        Err(st) => return Ok(st),
    };
    let mode = cut_u32(modef, "the mode")?;
    let _ = gpu::stz_gpu_batch_begin();
    let st = record(&pl, input, out, mode);
    let st_end = gpu::stz_gpu_batch_end();
    // the work buffers go once the batch is submitted (the submitted pass holds its own references)
    drop(pl);
    Ok(if st != gpu::OK { st } else { st_end })
}

#[cfg(test)]
mod tests {
    use super::*;

    // the cases of gpu_scan.zig's own tests
    #[test]
    fn levels_and_dispatches_of_a_scan() {
        assert_eq!(levels_for(1), 1);
        assert_eq!(levels_for(2048), 1);
        assert_eq!(levels_for(2049), 2);
        assert_eq!(levels_for(4194304), 2);
        assert_eq!(levels_for(4194305), 3);
        assert_eq!(levels_for(16777216), 3);
        assert_eq!(stz_gpu_scan_dispatches(100.0), Ok(1.0));
        assert_eq!(stz_gpu_scan_dispatches(2048.0), Ok(1.0));
        assert_eq!(stz_gpu_scan_dispatches(100000.0), Ok(3.0));
        assert_eq!(stz_gpu_scan_dispatches(16000000.0), Ok(5.0));
        assert_eq!(stz_gpu_scan_dispatches(0.0), Ok(0.0));
        assert!(stz_gpu_scan_dispatches(-1.0).is_err());
    }

    #[test]
    fn the_down_kernel_binds_its_offsets_and_the_top_kernel_does_not() {
        assert!(WGSL_SCAN_DOWN.contains("var carry = offs[g];"));
        assert!(WGSL_SCAN_DOWN.contains("@binding(4)"));
        assert!(WGSL_SCAN_TOP.contains("var carry = 0.0;"));
        assert!(!WGSL_SCAN_TOP.contains("@binding(4)"));
        assert!(WGSL_SCAN_REDUCE.starts_with("struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0)"));
        assert!(WGSL_SCAN_TOP.ends_with("  }\n}\n"));
    }
}
