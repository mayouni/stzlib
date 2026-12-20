//! GS3: the force layout on the GPU, a silent route beside layout::force -- graph_layout_gpu.zig at stzlib 52f8f9a00,
//! in Rust, over stz_gpucore (gpu.zig's port, the graph library's own copy, as the stats library carries its own).
//!
//! THE SAME ALGORITHM, NOT THE SAME BYTES (the Zig's own words): one thread a node accumulates its forces in index
//! order, with the processor's cooling schedule computed on the host by the processor's expression; the GPU's
//! division and square root round differently, so a large graph lands on a different, equally good arrangement. A
//! graph below the line never reaches the device; mode 1 never takes the route; any refusal answers false, the caller
//! runs the processor from the same seed, and the refusal is COUNTED. The WGSL kernel is the Zig's byte for byte.
//!
//! THE GRAPH LIBRARY'S DEVICE is this file's (one device per library, one owner).
//!
//! Differences from the Zig: the runtime path is kept whole (the Zig keeps 1,023 bytes) and read up to its first NUL;
//! setminnodes refuses a fraction, an infinity or a number past a size (the Zig cuts a fraction and stops the host on
//! the others), NaN and anything under 1 being 1 as the Zig's @max makes them; a buffer the core refuses with a reason
//! (none is reachable: every size here is a whole count) is a counted refusal.

use crate::layout::pow_whole_f32;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_gpucore::gpu;

static MIN_COLD: AtomicUsize = AtomicUsize::new(1500);
static MIN_WARM: AtomicUsize = AtomicUsize::new(300);

/// layouts served end to end by the device
pub const C_RUNS_GPU: usize = 0;
/// eligible layouts the device could not serve
pub const C_FALLBACK: usize = 1;
/// rounds dispatched on the device
pub const C_ROUNDS_GPU: usize = 2;
static COUNTERS: Mutex<[f64; 3]> = Mutex::new([0.0; 3]);

fn counters() -> MutexGuard<'static, [f64; 3]> {
    COUNTERS.lock().unwrap_or_else(PoisonError::into_inner)
}

const ST_UNKNOWN: u8 = 0;
const ST_OK: u8 = 1;
const ST_FAILED: u8 = 2;

struct Device {
    state: u8,
    runtime_path: Vec<u8>,
}

static DEVICE: Mutex<Device> = Mutex::new(Device { state: ST_UNKNOWN, runtime_path: Vec::new() });
static KERNEL: AtomicI64 = AtomicI64::new(0);

fn device() -> MutexGuard<'static, Device> {
    DEVICE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// graphgpuruntimepath(cPath) -> 1: where wgpu_native lives (the loader calls it); the device opens lazily at the
/// first layout over the line
pub fn runtime_path(path: &[u8]) -> i32 {
    device().runtime_path = path.to_vec();
    1
}

fn line_of(x: f64, what: &str) -> Result<usize, String> {
    let v = x.max(1.0);
    if !v.is_finite() || v.fract() != 0.0 || v >= 18_446_744_073_709_551_616.0 {
        return Err(format!("{what} is {x}, which is no whole size"));
    }
    usize::try_from(v as u64).map_err(|_| format!("{what} is {x}, past the largest size"))
}

/// graphforcegpusetminnodes(nCold, nWarm) -> 1: the lines, before and after the device is open
pub fn set_min_nodes(cold: f64, warm: f64) -> Result<i32, String> {
    let c = line_of(cold, "argument 1")?;
    let w = line_of(warm, "argument 2")?;
    MIN_COLD.store(c, Ordering::SeqCst);
    MIN_WARM.store(w, Ordering::SeqCst);
    Ok(1)
}

/// graphforcegpuminnodes(bWarm) -> the line
pub fn min_nodes(warm: f64) -> f64 {
    let v = if warm != 0.0 { MIN_WARM.load(Ordering::SeqCst) } else { MIN_COLD.load(Ordering::SeqCst) };
    v as f64
}

/// graphforcegpucounter(n) -> 0 layouts on the device, 1 refusals, 2 rounds on the device; 0 otherwise
pub fn counter(i: i32) -> f64 {
    usize::try_from(i).ok().and_then(|i| counters().get(i).copied()).unwrap_or(0.0)
}

/// graphforcegpucountersreset() -> 1
pub fn counters_reset() -> i32 {
    *counters() = [0.0; 3];
    1
}

/// graphforcegpustate() -> 0 never asked, 1 open, 2 refused
pub fn state() -> f64 {
    f64::from(device().state)
}

fn ensure_device() -> bool {
    let path = {
        let mut d = device();
        if d.state != ST_UNKNOWN {
            return d.state == ST_OK;
        }
        d.state = ST_FAILED;
        d.runtime_path.clone()
    };
    if !path.is_empty() {
        let end = path.iter().position(|&b| b == 0).unwrap_or(path.len());
        if gpu::stz_gpu_init(&path[..end]) == 1 {
            device().state = ST_OK;
        }
    }
    device().state == ST_OK
}

/// Is a graph of n nodes over the line for the device, as things stand now?
pub fn wants(n: usize) -> bool {
    let st = device().state;
    if st == ST_FAILED {
        return false;
    }
    let line = if st == ST_OK { MIN_WARM.load(Ordering::SeqCst) } else { MIN_COLD.load(Ordering::SeqCst) };
    n >= line
}

/// graph_layout.force's round, one thread a node: the Zig's WGSL_ROUND, byte for byte.
pub const WGSL_ROUND: &str = r"struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }
@group(0) @binding(0) var<uniform> tile : StzTile;
struct P { n : u32, pad : u32, kk : f32, temp : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> posIn : array<f32>;
@group(0) @binding(3) var<storage, read_write> posOut : array<f32>;
@group(0) @binding(4) var<storage, read> off : array<u32>;
@group(0) @binding(5) var<storage, read> tgt : array<u32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid : vec3<u32>) {
  let i = gid.x + tile.xoff * 64u;
  let n = p.n;
  let kk = p.kk;
  if (i >= n) { return; }
  let px = posIn[i * 2u];
  let py = posIn[i * 2u + 1u];
  var dx = 0.0;
  var dy = 0.0;
  for (var j = 0u; j < n; j = j + 1u) {
    if (j == i) { continue; }
    let ox = px - posIn[j * 2u];
    let oy = py - posIn[j * 2u + 1u];
    var d2 = ox * ox + oy * oy;
    if (d2 < 0.01) { d2 = 0.01; }
    let f = (kk * kk) / d2;
    dx = dx + ox * f;
    dy = dy + oy * f;
  }
  let s = off[i];
  let e = off[i + 1u];
  for (var q = s; q < e; q = q + 1u) {
    let j = tgt[q];
    if (j >= n) { continue; }
    let ox = posIn[j * 2u] - px;
    let oy = posIn[j * 2u + 1u] - py;
    let d = sqrt(ox * ox + oy * oy);
    if (d > 0.0001) {
      let f = d / kk;
      dx = dx + ox * f;
      dy = dy + oy * f;
    }
  }
  let mag = sqrt(dx * dx + dy * dy);
  var nx = px;
  var ny = py;
  if (mag > 0.0001) {
    let capped = min(mag, p.temp);
    nx = px + dx / mag * capped;
    ny = py + dy / mag * capped;
  }
  posOut[i * 2u] = nx;
  posOut[i * 2u + 1u] = ny;
}
";

fn refuse() -> bool {
    counters()[C_FALLBACK] += 1.0;
    false
}

/// The four buffers of one layout, freed when it ends, as the Zig's defer frees them.
struct Bufs([i64; 4]);

impl Drop for Bufs {
    fn drop(&mut self) {
        for &h in &self.0 {
            if h != 0 {
                let _ = gpu::stz_gpu_buffer_free(h);
            }
        }
    }
}

fn new_buffer(nbytes: usize) -> i64 {
    gpu::stz_gpu_buffer_new(nbytes as f64).unwrap_or(0)
}

/// Run layout::force's rounds on the device: pos (2n floats, the seed) is replaced by the layout. True when the device
/// served the whole layout; false when it did not, with pos untouched, so the caller runs the processor.
pub fn force(off: &[u32], src: &[u32], pos: &mut [f32], iters: u32, k: f32) -> bool {
    let n = pos.len() / 2;
    if n == 0 || off.len() < n + 1 {
        return refuse();
    }
    let Ok(n32) = u32::try_from(n) else { return refuse() };
    if !ensure_device() {
        return refuse();
    }
    if KERNEL.load(Ordering::SeqCst) == 0 {
        let kid = gpu::stz_gpu_kernel_compile(WGSL_ROUND.as_bytes());
        if kid == 0 {
            return refuse();
        }
        KERNEL.store(kid, Ordering::SeqCst);
    }
    let kernel = KERNEL.load(Ordering::SeqCst);
    let n_src = src.len().max(1);
    let bufs = Bufs([new_buffer(n * 8), new_buffer(n * 8), new_buffer((n + 1) * 4), new_buffer(n_src * 4)]);
    let [ha, hb, ho, ht] = bufs.0;
    if ha == 0 || hb == 0 || ho == 0 || ht == 0 {
        return refuse();
    }
    let pos_bytes: Vec<u8> = pos.iter().flat_map(|v| v.to_le_bytes()).collect();
    if gpu::stz_gpu_buffer_write(ha, &pos_bytes) != gpu::OK {
        return refuse();
    }
    let off_bytes: Vec<u8> = off[..n + 1].iter().flat_map(|v| v.to_le_bytes()).collect();
    if gpu::stz_gpu_buffer_write(ho, &off_bytes) != gpu::OK {
        return refuse();
    }
    if !src.is_empty() {
        let src_bytes: Vec<u8> = src.iter().flat_map(|v| v.to_le_bytes()).collect();
        if gpu::stz_gpu_buffer_write(ht, &src_bytes) != gpu::OK {
            return refuse();
        }
    }
    let wx = n.div_ceil(64);
    let (mut a, mut b) = (ha, hb);
    let _ = gpu::stz_gpu_batch_begin();
    let mut ok = true;
    let mut it: u32 = 0;
    while ok && it < iters {
        // the processor's schedule, by the processor's expression
        let temp: f32 = 100.0 * pow_whole_f32(0.94, it as f32);
        let mut prm = Vec::with_capacity(16);
        prm.extend_from_slice(&n32.to_le_bytes());
        prm.extend_from_slice(&0u32.to_le_bytes());
        prm.extend_from_slice(&k.to_le_bytes());
        prm.extend_from_slice(&temp.to_le_bytes());
        ok = matches!(gpu::stz_gpu_dispatch_params(kernel, &prm, &[a, b, ho, ht], wx as f64, 1.0), Ok(gpu::OK));
        std::mem::swap(&mut a, &mut b);
        it += 1;
    }
    let _ = gpu::stz_gpu_batch_end();
    if !ok {
        return refuse();
    }
    if gpu::stz_gpu_sync() != gpu::OK {
        return refuse();
    }
    // read into a scratch copy first, so a failed read leaves the seed for the processor
    let (st, bytes) = gpu::stz_gpu_buffer_read(a, n * 8);
    if st != gpu::OK || bytes.len() < n * 8 {
        return refuse();
    }
    for (i, c) in bytes.chunks_exact(4).take(n * 2).enumerate() {
        pos[i] = f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
    }
    let mut c = counters();
    c[C_RUNS_GPU] += 1.0;
    c[C_ROUNDS_GPU] += f64::from(iters);
    true
}
