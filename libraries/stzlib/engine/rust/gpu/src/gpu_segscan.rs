//! gpu_segscan.zig at stzlib 9f08c4dec, function for function (part F of GPU-SPLIT-01): segmented scan and segmented
//! reduction on the device. A nonzero flag at i starts a segment, and element 0 always does; the operator is 0 sum,
//! 1 max, 2 min. `segscan`: out[i] = the operator over i's segment up to i. `segreduce`: out[s] = the operator over
//! segment s, packed at the front of out, and the number of segments (the scan, a mask of segment ends, and
//! gpu_compact's compaction). The scan carries (flag, value) pairs in blocks of 256 -- 2 * levels - 1 dispatches in
//! one submit, levels counting blocks of 256. The reduction is limited to 16,777,216 elements; the scan to 2^32 - 1.
//! The first level's carried flags, the scan's values and the ends mask are kept between calls, given back by
//! `stz_gpu_segscan_release`, forgotten when the device closes.

use crate::bridge_f::{WG, ceil_div, check_buf, compile, dispatch_p, free_buffer, new_buffer, no_device, params, u32_of};
use crate::gpu;
use crate::gpu_compact;
use std::sync::{Mutex, MutexGuard};
use stz_gpucore::num::{cut_u32, cut_usize, f64_of_usize};

const MAX_LEVELS: usize = 6;

macro_rules! prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n"
    };
}

macro_rules! comb {
    () => {
        r"fn comb(op : u32, a : f32, b : f32) -> f32 {
  if (op == 0u) { return a + b; }
  if (op == 1u) { return max(a, b); }
  return min(a, b);
}
fn ident(op : u32) -> f32 {
  if (op == 0u) { return 0.0; }
  if (op == 1u) { return -3.4028235e38; }
  return 3.4028235e38;
}
"
    };
}

// phase 1: a group scans its (flag, value) pairs; every element's value and carried flag go out, and the block's
// total pair
const WGSL_SEG_BLOCKS: &str = concat!(
    prelude!(),
    comb!(),
    r"struct P { n : u32, op : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> srcv : array<f32>;
@group(0) @binding(3) var<storage, read> srcf : array<f32>;
@group(0) @binding(4) var<storage, read_write> dstv : array<f32>;
@group(0) @binding(5) var<storage, read_write> carried : array<f32>;
@group(0) @binding(6) var<storage, read_write> totv : array<f32>;
@group(0) @binding(7) var<storage, read_write> totf : array<f32>;
var<workgroup> av : array<f32, 256>;
var<workgroup> af : array<u32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>,
        @builtin(local_invocation_id) lid : vec3<u32>,
        @builtin(workgroup_id) wid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  let g = wid.x + tile.xoff;
  let l = lid.x;
  var x = ident(p.op);
  var f = 0u;
  if (i < p.n) {
    x = srcv[i];
    f = select(0u, 1u, srcf[i] != 0.0);
    if (i == 0u) { f = 1u; }
  }
  av[l] = x;
  af[l] = f;
  workgroupBarrier();
  for (var s = 1u; s < 256u; s = s << 1u) {
    var nv = av[l];
    var nf = af[l];
    if (l >= s) {
      let lv = av[l - s];
      let lf = af[l - s];
      if (nf == 0u) { nv = comb(p.op, lv, nv); }
      nf = nf | lf;
    }
    workgroupBarrier();
    av[l] = nv;
    af[l] = nf;
    workgroupBarrier();
  }
  if (i < p.n) {
    dstv[i] = av[l];
    carried[i] = f32(af[l]);
  }
  if (l == 255u) {
    totv[g] = av[255];
    totf[g] = f32(af[255]);
  }
}"
);

// phase 3: an element with no start before it in its block takes the scanned total of the blocks before it
const WGSL_SEG_ADD: &str = concat!(
    prelude!(),
    comb!(),
    r"struct P { n : u32, op : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read_write> dst : array<f32>;
@group(0) @binding(3) var<storage, read> carried : array<f32>;
@group(0) @binding(4) var<storage, read> offs : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  let g = i / 256u;
  if (g > 0u && carried[i] == 0.0) { dst[i] = comb(p.op, offs[g - 1u], dst[i]); }
}"
);

// the last element of each segment: the one before a flag, and the last of all
const WGSL_SEG_ENDS: &str = concat!(
    prelude!(),
    r"struct P { n : u32, op : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> flags : array<f32>;
@group(0) @binding(3) var<storage, read_write> ends : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 256u;
  if (i >= p.n) { return; }
  var e = 0.0;
  if (i == p.n - 1u) { e = 1.0; } else { if (flags[i + 1u] != 0.0) { e = 1.0; } }
  ends[i] = e;
}"
);

fn levels_for(n: usize) -> usize {
    let mut lv = 1;
    let mut m = n;
    while m > WG {
        m = ceil_div(m, WG);
        lv += 1;
    }
    lv
}

/// stzenginegpusegscandispatches(n): how many dispatches a segmented scan of n elements makes (a block pass at every
/// level, an offsets pass at every level but the top); 0 for n = 0.
pub fn stz_gpu_segscan_dispatches(nf: f64) -> Result<f64, String> {
    let n = cut_usize(nf, "the count")?;
    if n == 0 {
        return Ok(0.0);
    }
    Ok(f64_of_usize(2 * levels_for(n) - 1))
}

// ---- the scratch: the first level's carried flags, the scan's values, the ends mask ---------------------------------

struct Scratch {
    carried: i64,
    scan: i64,
    ends: i64,
    cap: usize,
    hooked: bool,
}

static SCRATCH: Mutex<Scratch> = Mutex::new(Scratch { carried: 0, scan: 0, ends: 0, cap: 0, hooked: false });

fn scratch() -> MutexGuard<'static, Scratch> {
    SCRATCH.lock().unwrap_or_else(|p| p.into_inner())
}

fn forget(s: &mut Scratch) {
    s.carried = 0;
    s.scan = 0;
    s.ends = 0;
    s.cap = 0;
}

fn on_device_close() {
    forget(&mut scratch());
}

fn scratch_free(s: &mut Scratch) {
    for id in [s.carried, s.scan, s.ends] {
        free_buffer(id);
    }
    forget(s);
}

fn alive(id: i64) -> bool {
    id != 0 && gpu::stz_gpu_buffer_size(id) >= 0.0
}

/// The scratch for n elements: (carried, scan, ends), or the status that stopped it.
fn ensure_scratch(n: usize) -> Result<(i64, i64, i64), i32> {
    let mut s = scratch();
    if !s.hooked {
        gpu::register_device_close_hook(on_device_close);
        s.hooked = true;
    }
    let live = alive(s.carried) && alive(s.scan) && alive(s.ends);
    if live && s.cap >= n {
        return Ok((s.carried, s.scan, s.ends));
    }
    if live {
        scratch_free(&mut s);
    } else {
        forget(&mut s);
    }
    s.carried = new_buffer(n * 4);
    s.scan = new_buffer(n * 4);
    s.ends = new_buffer(n * 4);
    if !(alive(s.carried) && alive(s.scan) && alive(s.ends)) {
        let dead = gpu::stz_gpu_is_available() == 0;
        scratch_free(&mut s);
        return Err(if dead { gpu::FALLBACK } else { gpu::TOO_LARGE });
    }
    s.cap = n;
    Ok((s.carried, s.scan, s.ends))
}

/// stzenginegpusegscanrelease(): give the scratch back; the next call makes it again.
pub fn stz_gpu_segscan_release() {
    scratch_free(&mut scratch());
}

/// The levels' own buffers, small except the first level's carried flags, which are the scratch. Freed when
/// dropped.
struct Plan {
    lv: usize,
    sizes: [usize; MAX_LEVELS],
    totv: [i64; MAX_LEVELS],
    totf: [i64; MAX_LEVELS],
    /// level l >= 1: its own scanned values
    scanv: [i64; MAX_LEVELS],
    /// level l >= 1: its carried flags (level 0 uses the scratch)
    carr: [i64; MAX_LEVELS],
    k_blocks: i64,
    k_add: i64,
}

impl Plan {
    fn free(&mut self) {
        for l in 0..self.lv {
            for id in [self.totv[l], self.totf[l], self.scanv[l], self.carr[l]] {
                free_buffer(id);
            }
            self.totv[l] = 0;
            self.totf[l] = 0;
            self.scanv[l] = 0;
            self.carr[l] = 0;
        }
    }
}

impl Drop for Plan {
    fn drop(&mut self) {
        self.free();
    }
}

fn plan_new(n: usize) -> Result<Plan, i32> {
    let mut pl = Plan {
        lv: 0,
        sizes: [0; MAX_LEVELS],
        totv: [0; MAX_LEVELS],
        totf: [0; MAX_LEVELS],
        scanv: [0; MAX_LEVELS],
        carr: [0; MAX_LEVELS],
        k_blocks: compile(WGSL_SEG_BLOCKS),
        k_add: compile(WGSL_SEG_ADD),
    };
    if pl.k_blocks == 0 || pl.k_add == 0 {
        return Err(gpu::GPU_ERROR);
    }
    let lv = levels_for(n);
    if lv > MAX_LEVELS {
        return Err(gpu::TOO_LARGE);
    }
    let mut m = n;
    for l in 0..lv {
        pl.sizes[l] = m;
        m = ceil_div(m, WG);
    }
    pl.lv = lv;
    for l in 0..lv {
        let nbl = ceil_div(pl.sizes[l], WG);
        pl.totv[l] = new_buffer(nbl * 4);
        pl.totf[l] = new_buffer(nbl * 4);
        let mut ok = pl.totv[l] != 0 && pl.totf[l] != 0;
        if l > 0 {
            pl.scanv[l] = new_buffer(pl.sizes[l] * 4);
            pl.carr[l] = new_buffer(pl.sizes[l] * 4);
            ok = ok && pl.scanv[l] != 0 && pl.carr[l] != 0;
        }
        if !ok {
            let dead = gpu::stz_gpu_is_available() == 0;
            pl.free();
            return Err(if dead { gpu::FALLBACK } else { gpu::TOO_LARGE });
        }
    }
    Ok(pl)
}

fn seg_params(n: usize, op: u32) -> [u8; 16] {
    params([u32_of(n), op, 0, 0])
}

fn record(pl: &Plan, input: i64, flags: i64, out: i64, op: u32, carried0: i64) -> i32 {
    let mut st = gpu::OK;
    let mut l = 0;
    while st == gpu::OK && l < pl.lv {
        let sv = if l == 0 { input } else { pl.totv[l - 1] };
        let sf = if l == 0 { flags } else { pl.totf[l - 1] };
        let dv = if l == 0 { out } else { pl.scanv[l] };
        let cf = if l == 0 { carried0 } else { pl.carr[l] };
        st = dispatch_p(pl.k_blocks, &seg_params(pl.sizes[l], op), &[sv, sf, dv, cf, pl.totv[l], pl.totf[l]], ceil_div(pl.sizes[l], WG));
        l += 1;
    }
    let mut u = pl.lv - 1;
    while st == gpu::OK && u > 0 {
        u -= 1;
        let dv = if u == 0 { out } else { pl.scanv[u] };
        let cf = if u == 0 { carried0 } else { pl.carr[u] };
        st = dispatch_p(pl.k_add, &seg_params(pl.sizes[u], op), &[dv, cf, pl.scanv[u + 1]], ceil_div(pl.sizes[u], WG));
    }
    st
}

/// The checks both ops share: a device, 1 <= n <= limit (TOO_LARGE past it, before any buffer is looked at), a known
/// operator, three distinct buffers that can hold n.
fn check(input: i64, flags: i64, out: i64, n: usize, opf: f64, limit: usize) -> i32 {
    if no_device() {
        return gpu::FALLBACK;
    }
    if n == 0 {
        return gpu::BAD_ARG;
    }
    if n > limit {
        return gpu::TOO_LARGE;
    }
    if opf != 0.0 && opf != 1.0 && opf != 2.0 {
        return gpu::BAD_ARG;
    }
    if input == 0 || flags == 0 || out == 0 || input == flags || input == out || flags == out {
        return gpu::BAD_ARG;
    }
    for id in [input, flags, out] {
        let st = check_buf(id, n);
        if st != gpu::OK {
            return st;
        }
    }
    gpu::OK
}

/// stzenginegpuopsegscan(in, flags, out, n, op): out[i] = the operator over the elements of i's segment up to i. in,
/// flags and out distinct buffers of n f32s.
pub fn stz_gpu_op_segscan(input: i64, flags: i64, out: i64, nf: f64, opf: f64) -> Result<i32, String> {
    let n = cut_usize(nf, "the count")?;
    let mut st = check(input, flags, out, n, opf, usize::try_from(u32::MAX).unwrap_or(usize::MAX));
    if st != gpu::OK {
        return Ok(st);
    }
    let op = cut_u32(opf, "the operator")?;
    let (carried, _, _) = match ensure_scratch(n) {
        Ok(ids) => ids,
        Err(st) => return Ok(st),
    };
    let pl = match plan_new(n) {
        Ok(pl) => pl,
        Err(st) => return Ok(st),
    };
    let _ = gpu::stz_gpu_batch_begin();
    st = record(&pl, input, flags, out, op, carried);
    let st_end = gpu::stz_gpu_batch_end();
    drop(pl);
    Ok(if st != gpu::OK { st } else { st_end })
}

/// stzenginegpuopsegreduce(in, flags, out, n, op): out[s] = the operator over segment s, packed at the front of out;
/// the status and the number of segments. out must hold n numbers; only the first count are written.
pub fn stz_gpu_op_segreduce(input: i64, flags: i64, out: i64, nf: f64, opf: f64) -> Result<(i32, f64), String> {
    let n = cut_usize(nf, "the count")?;
    let mut st = check(input, flags, out, n, opf, gpu_compact::MAX_N);
    if st != gpu::OK {
        return Ok((st, 0.0));
    }
    let op = cut_u32(opf, "the operator")?;
    let (carried, scan, ends) = match ensure_scratch(n) {
        Ok(ids) => ids,
        Err(st) => return Ok((st, 0.0)),
    };
    let pl = match plan_new(n) {
        Ok(pl) => pl,
        Err(st) => return Ok((st, 0.0)),
    };
    let k_ends = compile(WGSL_SEG_ENDS);
    if k_ends == 0 {
        return Ok((gpu::GPU_ERROR, 0.0));
    }
    let _ = gpu::stz_gpu_batch_begin();
    st = record(&pl, input, flags, scan, op, carried);
    if st == gpu::OK {
        st = dispatch_p(k_ends, &seg_params(n, 0), &[flags, ends], ceil_div(n, WG));
    }
    let st_end = gpu::stz_gpu_batch_end();
    if st != gpu::OK {
        return Ok((st, 0.0));
    }
    if st_end != gpu::OK {
        return Ok((st_end, 0.0));
    }
    // the last element of each segment holds its total: keep exactly those
    let r = gpu_compact::stz_gpu_op_compact(scan, ends, out, nf);
    drop(pl);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    // the cases of gpu_segscan.zig's own test
    #[test]
    fn a_segmented_scan_is_as_many_dispatches_as_a_scan() {
        assert_eq!(stz_gpu_segscan_dispatches(256.0), Ok(1.0));
        assert_eq!(stz_gpu_segscan_dispatches(257.0), Ok(3.0));
        assert_eq!(stz_gpu_segscan_dispatches(65537.0), Ok(5.0));
        assert_eq!(stz_gpu_segscan_dispatches(0.0), Ok(0.0));
    }
}
