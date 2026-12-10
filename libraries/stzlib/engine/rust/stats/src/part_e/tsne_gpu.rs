//! `tsne_gpu.zig` at stzlib 9f08c4dec (lines 1-548; its test block is the first unit test below): GS6a and GS6b, the
//! t-SNE epoch and the joint P on the device, a silent seam inside tsne.run -- P built on the device (one workgroup
//! per row: the squared distances, the bandwidth search, the row normalised; a second dispatch symmetrises) and left
//! resident, the positions uploaded per epoch, three dispatches in one batched pass (per-row q-sums, the total, the
//! gradient with q recomputed), the gradient and the KL partials read back. No device, no runtime, dims != 2, a corpus
//! under the gate, or any refusal mid-run: the CPU block in tsne.run answers, and the refusal is COUNTED.
//! With the bridge's names of this file (ring_bridge_stats.zig): tsnegpujointp, tsnegpuruntimepath, tsnegpusetminn,
//! tsnegpuminn, tsnegpucounter, tsnegpucountersreset, tsnegpustate, and the device's error slots, statsgpufirsterror and
//! statsgpulasterror.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! THE STATS LIBRARY'S DEVICE IS OPENED HERE AND NOWHERE ELSE (`ensure_device`, which umap_gpu and kmeans_gpu ask):
//! once, at the first eligible fit, from the runtime path the loader handed over; never in a CPU path, and never when
//! no path was given. The device layer is stz_gpucore (gpu.zig's port), the stats library's own copy. The WGSL kernels
//! are the Zig's byte for byte (the unit tests check each against the Zig's by length and FNV-1a).
//!
//! Differences from the Zig:
//! * the runtime path is kept whole (the Zig keeps 511 bytes of it, and a longer path names another file); it is
//!   read up to its first NUL, as the Zig's C string is;
//! * the gate (tsnegpusetminn) is read by the stats input rule: @max(n, 1) as the Zig applies it (NaN and anything
//!   under 1 are 1), then a fraction is refused (Zig truncates it), and an infinity or a number past a size is refused
//!   (Zig stops the host);
//! * a size the kernels' params cannot carry (n or d past a u32), a byte count past a usize, or a slice shorter than
//!   its shape is a COUNTED refusal and the CPU answers, where the Zig stops the host or reads past the slice: none is
//!   reachable from tsne.run, which allocates the n x n matrix first;
//! * an allocation that fails is a counted refusal, as in the Zig (the read-back's room is made by stz_gpucore, whose
//!   buffer is at most the VRAM budget);
//! * a Session also releases its buffers when it is dropped: release() is idempotent, so the caller's explicit release
//!   (the Zig's defer) and the drop are one release;
//! * tsnegpujointp refuses a value of x, or a perplexity, that is not finite: the device computes in f32 WGSL, where
//!   NaN and the infinities give indeterminate values, so the matrix could look valid and not be (the Zig answers it);
//!   the shape checks come first and answer 0 as the Zig does; an n * n past a usize answers 0 (Zig stops the host).

use super::gpu_verify::{
    self as verify, Owned, compile, dispatch, f32_bytes, f32_bytes_from, f32s_of, free_buf, new_buffer, try_vec,
    u32_bytes, whole_usize,
};
use super::zmath;
use crate::lists::{self, Reply};
use crate::numeric::f64_of;
use std::ffi::c_int;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_gpucore::gpu;
use stz_gpucore::num::f32_of;
use stz_seam::{Answer, RppVal};

const ST_UNKNOWN: u8 = 0;
const ST_OK: u8 = 1;
const ST_FAILED: u8 = 2;

/// The device's state (0 untried, 1 live, 2 failed) and the runtime's path.
struct Device {
    state: u8,
    runtime_path: Vec<u8>,
}

static DEVICE: Mutex<Device> = Mutex::new(Device { state: ST_UNKNOWN, runtime_path: Vec::new() });

fn device() -> MutexGuard<'static, Device> {
    DEVICE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The gate: corpora below this stay on the CPU (500, the conservative default).
static MIN_N: AtomicUsize = AtomicUsize::new(500);

/// epochs served by the device
pub const C_EPOCHS_GPU: usize = 0;
/// eligible fits (or epochs) the device could not serve
pub const C_FALLBACK: usize = 1;
/// fits that ran at least one epoch on the device
pub const C_FITS_GPU: usize = 2;
/// P matrices built on the device (GS6b)
pub const C_PBUILD_GPU: usize = 3;

static COUNTERS: Mutex<[f64; 4]> = Mutex::new([0.0; 4]);

fn counters() -> MutexGuard<'static, [f64; 4]> {
    COUNTERS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn count(i: usize) {
    if let Some(c) = counters().get_mut(i) {
        *c += 1.0;
    }
}

pub fn stz_tsne_gpu_runtime_path(path: &[u8]) {
    device().runtime_path = path.to_vec();
}

/// The gate, @max(nf, 1) as the Zig takes it; refused when that is no whole size.
pub fn stz_tsne_gpu_set_min_n(nf: f64) -> Result<(), String> {
    MIN_N.store(whole_usize(nf.max(1.0), "the gate")?, Ordering::SeqCst);
    Ok(())
}

pub fn stz_tsne_gpu_min_n() -> f64 {
    f64_of(MIN_N.load(Ordering::SeqCst))
}

pub fn stz_tsne_gpu_state() -> f64 {
    f64::from(device().state)
}

pub fn stz_tsne_gpu_counter(i: i32) -> f64 {
    usize::try_from(i).ok().and_then(|i| counters().get(i).copied()).unwrap_or(0.0)
}

pub fn stz_tsne_gpu_counters_reset() {
    *counters() = [0.0; 4];
}

/// The stats library's device -- umap_gpu and kmeans_gpu ask here too (one device per library, one owner). Tried
/// once: Init with the runtime's path when one was given; the answer is kept.
pub fn ensure_device() -> bool {
    let path = {
        let mut d = device();
        if d.state != ST_UNKNOWN {
            return d.state == ST_OK;
        }
        d.state = ST_FAILED;
        d.runtime_path.clone()
    };
    if !path.is_empty() {
        // the Zig hands Init a C string: the path up to its first NUL
        let end = path.iter().position(|&b| b == 0).unwrap_or(path.len());
        if gpu::stz_gpu_init(&path[..end]) == 1 {
            device().state = ST_OK;
        }
    }
    device().state == ST_OK
}

// ---- the kernels -----------------------------------------------------------------------------------------------------

macro_rules! prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n"
    };
}

const WGSL_QSUM: &str = concat!(
    prelude!(),
    r"struct P { n : u32, dims : u32, ex : f32, pad : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> y : array<f32>;
@group(0) @binding(3) var<storage, read_write> qpart : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let i = wid.x + tile.xoff;
  var acc = 0.0;
  if (i < p.n) {
    let yi0 = y[i * 2u];
    let yi1 = y[i * 2u + 1u];
    for (var j = lid.x; j < p.n; j = j + 256u) {
      if (j != i) {
        let dx = yi0 - y[j * 2u];
        let dy = yi1 - y[j * 2u + 1u];
        acc = acc + 1.0 / (1.0 + dx * dx + dy * dy);
      }
    }
  }
  sh[lid.x] = acc;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (lid.x < s) { sh[lid.x] = sh[lid.x] + sh[lid.x + s]; }
    workgroupBarrier();
  }
  if (lid.x == 0u && i < p.n) { qpart[i] = sh[0]; }
}"
);

const WGSL_REDUCE: &str = concat!(
    prelude!(),
    r"struct P { n : u32, dims : u32, ex : f32, pad : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> qpart : array<f32>;
@group(0) @binding(3) var<storage, read_write> qsum : array<f32>;
var<workgroup> sh : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(local_invocation_id) lid : vec3<u32>) {
  var acc = 0.0;
  for (var t = lid.x + tile.xoff; t < p.n; t = t + 256u) { acc = acc + qpart[t]; }
  sh[lid.x] = acc;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (lid.x < s) { sh[lid.x] = sh[lid.x] + sh[lid.x + s]; }
    workgroupBarrier();
  }
  if (lid.x == 0u) { qsum[0] = sh[0]; }
}"
);

const WGSL_GRAD: &str = concat!(
    prelude!(),
    r"struct P { n : u32, dims : u32, ex : f32, pad : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> pm : array<f32>;
@group(0) @binding(3) var<storage, read> y : array<f32>;
@group(0) @binding(4) var<storage, read> qsum : array<f32>;
@group(0) @binding(5) var<storage, read_write> dy : array<f32>;
@group(0) @binding(6) var<storage, read_write> klpart : array<f32>;
var<workgroup> s0 : array<f32, 256>;
var<workgroup> s1 : array<f32, 256>;
var<workgroup> s2 : array<f32, 256>;
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let i = wid.x + tile.xoff;
  var a0 = 0.0;
  var a1 = 0.0;
  var kl = 0.0;
  if (i < p.n) {
    let qs = qsum[0];
    let yi0 = y[i * 2u];
    let yi1 = y[i * 2u + 1u];
    let row = i * p.n;
    for (var j = lid.x; j < p.n; j = j + 256u) {
      if (j != i) {
        let dx = yi0 - y[j * 2u];
        let dyv = yi1 - y[j * 2u + 1u];
        let q = 1.0 / (1.0 + dx * dx + dyv * dyv);
        let qij = q / qs;
        let pij = pm[row + j] * p.ex;
        if (pij > 1e-12 && qij > 1e-12) { kl = kl + pij * log(pij / qij); }
        let mult = (pij - qij) * q;
        a0 = a0 + 4.0 * mult * dx;
        a1 = a1 + 4.0 * mult * dyv;
      }
    }
  }
  s0[lid.x] = a0;
  s1[lid.x] = a1;
  s2[lid.x] = kl;
  workgroupBarrier();
  for (var s = 128u; s > 0u; s = s >> 1u) {
    if (lid.x < s) {
      s0[lid.x] = s0[lid.x] + s0[lid.x + s];
      s1[lid.x] = s1[lid.x] + s1[lid.x + s];
      s2[lid.x] = s2[lid.x] + s2[lid.x + s];
    }
    workgroupBarrier();
  }
  if (lid.x == 0u && i < p.n) {
    dy[i * 2u] = s0[0];
    dy[i * 2u + 1u] = s1[0];
    klpart[i] = s2[0];
  }
}"
);

// ---- GS6b: the P build -------------------------------------------------------------------------------------------------
//
// One workgroup per row i, three passes inside it: the squared distances of the row (x_i staged in workgroup memory),
// the bandwidth search -- up to 50 tries, the CPU's rule -- and the row at the LAST EVALUATED beta normalised, with
// the CPU's underflow fallback (an all-zero row becomes uniform). A second dispatch symmetrises: each unordered pair
// is owned by the row with the smaller index. The matrix stays resident for the epochs.

const WGSL_PROWS: &str = concat!(
    prelude!(),
    r"struct P { n : u32, d : u32, tgt : f32, pad : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> x : array<f32>;
@group(0) @binding(3) var<storage, read_write> pm : array<f32>;
var<workgroup> xi : array<f32, 1024>;
var<workgroup> s0 : array<f32, 256>;
var<workgroup> s1 : array<f32, 256>;
var<workgroup> wbeta : f32;
var<workgroup> wlo : f32;
var<workgroup> whi : f32;
var<workgroup> wdone : u32;
var<workgroup> wsum : f32;
var<workgroup> wlast : f32;
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let i = wid.x + tile.xoff;
  let n = p.n;
  let d = p.d;
  if (i < n) {
    let row = i * n;
    for (var k = lid.x; k < d; k = k + 256u) { xi[k] = x[i * d + k]; }
    if (lid.x == 0u) { wbeta = 1.0; wlo = 0.0; whi = 1e30; wdone = 0u; wsum = 0.0; wlast = 1.0; }
    workgroupBarrier();
    for (var j = lid.x; j < n; j = j + 256u) {
      var acc = 0.0;
      for (var k = 0u; k < d; k = k + 1u) { let df = xi[k] - x[j * d + k]; acc = acc + df * df; }
      pm[row + j] = acc;
    }
    workgroupBarrier();
    for (var t = 0u; t < 50u; t = t + 1u) {
      let done = workgroupUniformLoad(&wdone);
      if (done == 1u) { break; }
      let beta = workgroupUniformLoad(&wbeta);
      var sp = 0.0;
      var spd = 0.0;
      for (var j = lid.x; j < n; j = j + 256u) {
        if (j != i) { let dd = pm[row + j]; let e = exp(-dd * beta); sp = sp + e; spd = spd + dd * e; }
      }
      s0[lid.x] = sp;
      s1[lid.x] = spd;
      workgroupBarrier();
      for (var s = 128u; s > 0u; s = s >> 1u) {
        if (lid.x < s) { s0[lid.x] = s0[lid.x] + s0[lid.x + s]; s1[lid.x] = s1[lid.x] + s1[lid.x + s]; }
        workgroupBarrier();
      }
      if (lid.x == 0u) {
        let sum = s0[0];
        wlast = beta;
        wsum = sum;
        if (sum <= 0.0) {
          wdone = 1u;
        } else {
          let h = log(sum) + beta * s1[0] / sum;
          let diff = h - p.tgt;
          if (abs(diff) < 1e-5) {
            wdone = 1u;
          } else if (diff > 0.0) {
            wlo = beta;
            if (whi >= 1e30) { wbeta = beta * 2.0; } else { wbeta = (beta + whi) * 0.5; }
          } else {
            whi = beta;
            wbeta = (beta + wlo) * 0.5;
          }
        }
      }
      workgroupBarrier();
    }
    let beta = workgroupUniformLoad(&wlast);
    let sum = workgroupUniformLoad(&wsum);
    for (var j = lid.x; j < n; j = j + 256u) {
      if (j == i) { pm[row + j] = 0.0; }
      else if (sum <= 0.0) { pm[row + j] = 1.0 / f32(n - 1u); }
      else { pm[row + j] = exp(-pm[row + j] * beta) / sum; }
    }
  }
}"
);

const WGSL_PSYM: &str = concat!(
    prelude!(),
    r"struct P { n : u32, d : u32, tgt : f32, pad : f32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read_write> pm : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let i = wid.x + tile.xoff;
  let n = p.n;
  if (i >= n) { return; }
  let row = i * n;
  let scale = 1.0 / (2.0 * f32(n));
  for (var j = i + 1u + lid.x; j < n; j = j + 256u) {
    let v = (pm[row + j] + pm[j * n + i]) * scale;
    pm[row + j] = v;
    pm[j * n + i] = v;
  }
  if (lid.x == 0u) { pm[row + i] = 0.0; }
}"
);

/// The P a fit just built stays on the device for its epochs: (the buffer, its n).
static P_RESIDENT: Mutex<(i64, usize)> = Mutex::new((0, 0));

fn resident() -> MutexGuard<'static, (i64, usize)> {
    P_RESIDENT.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn drop_resident_p() {
    let (id, _) = std::mem::replace(&mut *resident(), (0, 0));
    free_buf(id);
}

/// Build the joint P on the device: true with p_out filled (f64, for the CPU parts of the fit and for the fallback)
/// and the matrix resident for prepare() to adopt. `force` bypasses the gate (a guard's door). false = the CPU builds
/// it, exactly as before; a refusal after eligibility counts.
pub fn build_p(x: &[f64], n: usize, d: usize, perplexity: f64, p_out: &mut [f64], force: bool) -> bool {
    if n < 4 || d == 0 || d > 1024 {
        return false;
    }
    if !force && n < MIN_N.load(Ordering::SeqCst) {
        return false;
    }
    if !ensure_device() {
        count(C_FALLBACK);
        return false;
    }
    drop_resident_p();
    let (Some(nd), Some(nn)) = (n.checked_mul(d), n.checked_mul(n)) else {
        return refuse_p();
    };
    let (Some(nd4), Some(nn4)) = (nd.checked_mul(4), nn.checked_mul(4)) else {
        return refuse_p();
    };
    let (Some(xs), Ok(nu), Ok(du)) = (x.get(..nd), u32::try_from(n), u32::try_from(d)) else {
        return refuse_p();
    };
    if p_out.len() < nn {
        return refuse_p();
    }
    let Some(xf) = f32_bytes_from(xs) else {
        return refuse_p();
    };
    let b_x = Owned(new_buffer(nd4));
    let b_p = new_buffer(nn4);
    if b_x.0 == 0 || b_p == 0 {
        free_buf(b_p);
        return refuse_p();
    }
    if gpu::stz_gpu_buffer_write(b_x.0, &xf) != gpu::OK {
        free_buf(b_p);
        return refuse_p();
    }
    let k_rows = compile(WGSL_PROWS);
    let k_sym = compile(WGSL_PSYM);
    if k_rows == 0 || k_sym == 0 {
        free_buf(b_p);
        return refuse_p();
    }
    let _ = verify::stz_gpu_wake(400.0);
    // `@floatCast(@log(perplexity))`: compiler_rt's log, then the f32 the shader reads
    let params = u32_bytes(&[nu, du, f32_of(zmath::log(perplexity)).to_bits(), 0]);
    let _ = gpu::stz_gpu_batch_begin();
    let mut st = dispatch(k_rows, &params, &[b_x.0, b_p], n);
    if st == gpu::OK {
        st = dispatch(k_sym, &params, &[b_p], n);
    }
    let _ = gpu::stz_gpu_batch_end();
    if st != gpu::OK {
        free_buf(b_p);
        return refuse_p();
    }
    let (rs, pf) = gpu::stz_gpu_buffer_read(b_p, nn4);
    if rs != gpu::OK {
        free_buf(b_p);
        return refuse_p();
    }
    for (o, c) in p_out.iter_mut().zip(pf.chunks_exact(4)) {
        *o = f64::from(f32::from_ne_bytes([c[0], c[1], c[2], c[3]]));
    }
    *resident() = (b_p, n);
    count(C_PBUILD_GPU);
    true
}

fn refuse_p() -> bool {
    count(C_FALLBACK);
    false
}

// ---- a fit's session ---------------------------------------------------------------------------------------------------

pub struct Session {
    pub n: usize,
    pub b_p: i64,
    pub b_y: i64,
    pub b_qp: i64,
    pub b_qs: i64,
    pub b_dy: i64,
    pub b_kl: i64,
    pub k_q: i64,
    pub k_r: i64,
    pub k_g: i64,
    pub yf: Vec<f32>,
    pub dyf: Vec<f32>,
    pub klf: Vec<f32>,
    pub served: bool,
}

impl Drop for Session {
    fn drop(&mut self) {
        release(self);
    }
}

/// Prepare a fit: eligibility, the device, P resident as f32, the buffers. None = the CPU path, with a counted
/// fallback when the fit WAS eligible.
pub fn prepare(p: &[f64], n: usize, dims: usize) -> Option<Session> {
    if dims != 2 || n < MIN_N.load(Ordering::SeqCst) {
        return None;
    }
    if !ensure_device() {
        count(C_FALLBACK);
        return None;
    }
    // the P the device just built for this fit is adopted, not re-uploaded
    let mut adopted: i64 = 0;
    let (rid, rn) = *resident();
    if rn == n && rid != 0 && gpu::stz_gpu_buffer_size(rid) >= 0.0 {
        adopted = rid;
        *resident() = (0, 0);
    }
    let sizes = n.checked_mul(n).and_then(|nn| Some((nn, nn.checked_mul(4)?, n.checked_mul(8)?, n.checked_mul(4)?)));
    let Some((nn, nn4, n8, n4)) = sizes else {
        free_buf(adopted);
        return refuse();
    };
    let pf = if adopted != 0 { Some(Vec::new()) } else { p.get(..nn).and_then(f32_bytes_from) };
    let Some(pf) = pf else {
        return refuse();
    };

    let mut s = Session {
        n,
        b_p: if adopted != 0 { adopted } else { new_buffer(nn4) },
        b_y: new_buffer(n8),
        b_qp: new_buffer(n4),
        b_qs: new_buffer(16),
        b_dy: new_buffer(n8),
        b_kl: new_buffer(n4),
        k_q: compile(WGSL_QSUM),
        k_r: compile(WGSL_REDUCE),
        k_g: compile(WGSL_GRAD),
        yf: Vec::new(),
        dyf: Vec::new(),
        klf: Vec::new(),
        served: false,
    };
    let ok = s.b_p != 0
        && s.b_y != 0
        && s.b_qp != 0
        && s.b_qs != 0
        && s.b_dy != 0
        && s.b_kl != 0
        && s.k_q != 0
        && s.k_r != 0
        && s.k_g != 0
        && (adopted != 0 || gpu::stz_gpu_buffer_write(s.b_p, &pf) == gpu::OK);
    if !ok {
        release(&mut s);
        return refuse();
    }
    let (Some(yf), Some(dyf), Some(klf)) = (try_vec(n * 2, 0f32), try_vec(n * 2, 0f32), try_vec(n, 0f32)) else {
        release(&mut s);
        return refuse();
    };
    s.yf = yf;
    s.dyf = dyf;
    s.klf = klf;
    // a sleeping laptop GPU pays ~2 ms per submit until it is woken (GK1); one wake per fit, before the first epoch
    let _ = verify::stz_gpu_wake(400.0);
    Some(s)
}

/// One epoch: dy (n x 2, f64) and the KL for the record. None = the device refused mid-run; the caller drops to the
/// CPU block and releases.
pub fn epoch(s: &mut Session, y: &[f64], scale: f64, dy: &mut [f64]) -> Option<f64> {
    let n = s.n;
    let (Some(n2), Ok(nu)) = (n.checked_mul(2), u32::try_from(n)) else {
        return refuse();
    };
    let (Some(ys), true) = (y.get(..n2), dy.len() >= n2 && s.yf.len() >= n2) else {
        return refuse();
    };
    for (o, &v) in s.yf.iter_mut().zip(ys) {
        *o = f32_of(v);
    }
    if gpu::stz_gpu_buffer_write(s.b_y, &f32_bytes(&s.yf[..n2])) != gpu::OK {
        return refuse();
    }
    let params = u32_bytes(&[nu, 2, f32_of(scale).to_bits(), 0]);
    let _ = gpu::stz_gpu_batch_begin();
    let mut st = dispatch(s.k_q, &params, &[s.b_y, s.b_qp], n);
    if st == gpu::OK {
        st = dispatch(s.k_r, &params, &[s.b_qp, s.b_qs], 1);
    }
    if st == gpu::OK {
        st = dispatch(s.k_g, &params, &[s.b_p, s.b_y, s.b_qs, s.b_dy, s.b_kl], n);
    }
    let _ = gpu::stz_gpu_batch_end();
    if st != gpu::OK {
        return refuse();
    }
    let (rs, b) = gpu::stz_gpu_buffer_read(s.b_dy, n2 * 4);
    if rs != gpu::OK {
        return refuse();
    }
    s.dyf = f32s_of(&b);
    let (rs, b) = gpu::stz_gpu_buffer_read(s.b_kl, n * 4);
    if rs != gpu::OK {
        return refuse();
    }
    s.klf = f32s_of(&b);
    for (o, &v) in dy.iter_mut().zip(&s.dyf) {
        *o = f64::from(v);
    }
    let mut kl = 0.0;
    for &v in &s.klf {
        kl += f64::from(v);
    }
    count(C_EPOCHS_GPU);
    if !s.served {
        s.served = true;
        count(C_FITS_GPU);
    }
    Some(kl)
}

fn refuse<T>() -> Option<T> {
    count(C_FALLBACK);
    None
}

pub fn release(s: &mut Session) {
    free_buf(s.b_p);
    free_buf(s.b_y);
    free_buf(s.b_qp);
    free_buf(s.b_qs);
    free_buf(s.b_dy);
    free_buf(s.b_kl);
    s.b_p = 0;
    s.b_y = 0;
    s.b_qp = 0;
    s.b_qs = 0;
    s.b_dy = 0;
    s.b_kl = 0;
    s.yf = Vec::new();
    s.dyf = Vec::new();
    s.klf = Vec::new();
}

// ---- the bridge's names (ring_bridge_stats.zig) -------------------------------------------------------------------------

/// tsnegpujointp(list x, n usize, d usize, perplexity) -> the joint P, flat n*n, built on the device past its gate; 0
/// when the shape is not one (n < 4, d = 0, n * d not the list's length) or the device refuses.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tsne_gpu_joint_p(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetsnegpujointp", args, argc, out, |a, vals| {
            a.expect(4)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            if n < 4 || d == 0 || n.checked_mul(d) != Some(x.len()) {
                return Ok(zero());
            }
            let perplexity = a.f64(4)?;
            // the device computes in f32 WGSL, where NaN and the infinities are indeterminate: refused, not answered
            if let Some(v) = x.iter().find(|v| !v.is_finite()) {
                return Err(a.refuse(format!("argument 1 holds {v}, and the device takes finite numbers only")));
            }
            if !perplexity.is_finite() {
                return Err(a.refuse(format!("argument 4 is {perplexity}, and a finite perplexity is wanted")));
            }
            let Some(mut pm) = n.checked_mul(n).and_then(|nn| try_vec(nn, 0.0f64)) else {
                return Ok(zero());
            };
            if !build_p(&x, n, d, perplexity, &mut pm, true) {
                return Ok(zero());
            }
            drop_resident_p();
            Ok(Reply::numbers(pm))
        })
    }
}

/// The bridge's answer 0.
fn zero() -> Reply {
    Reply::Value(Answer::Int(0))
}

/// tsnegpuruntimepath(path) -> 1: where the wgpu runtime lives (the loader calls it)
pub fn tsne_gpu_runtime_path(path: &[u8]) -> Result<i32, String> {
    stz_tsne_gpu_runtime_path(path);
    Ok(1)
}

/// tsnegpusetminn(n) -> 1
pub fn tsne_gpu_set_min_n(n: f64) -> Result<i32, String> {
    stz_tsne_gpu_set_min_n(n)?;
    Ok(1)
}

/// tsnegpuminn() -> the gate, a number
pub fn tsne_gpu_min_n() -> Result<f64, String> {
    Ok(stz_tsne_gpu_min_n())
}

/// tsnegpucounter(which) -> 0 epochs on the device, 1 fallbacks, 2 fits served, 3 P built on the device; 0 otherwise
pub fn tsne_gpu_counter(i: i32) -> Result<f64, String> {
    Ok(stz_tsne_gpu_counter(i))
}

/// tsnegpucountersreset() -> 1
pub fn tsne_gpu_counters_reset() -> Result<i32, String> {
    stz_tsne_gpu_counters_reset();
    Ok(1)
}

/// tsnegpustate() -> 0 untried, 1 live, 2 failed
pub fn tsne_gpu_state() -> Result<f64, String> {
    Ok(stz_tsne_gpu_state())
}

/// statsgpufirsterror() -> the first device error of this library since the last clear, a text: the stats library's
/// device speaks through its own copy of the device layer, whose slots the t-SNE, UMAP and k-means kernels write
pub fn stats_gpu_first_error() -> Result<Vec<u8>, String> {
    Ok(gpu::first_error())
}

/// statsgpulasterror() -> the last device error of this library, a text
pub fn stats_gpu_last_error() -> Result<Vec<u8>, String> {
    Ok(gpu::last_error())
}

#[cfg(test)]
mod tests {
    use super::super::gpu_verify::tests::fnv;
    use super::*;

    /// The tests of this module touch the gate: one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn the_gate_refuses_shapes_the_kernels_do_not_cover_without_touching_a_device() {
        let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        MIN_N.store(500, Ordering::SeqCst);
        let before = stz_tsne_gpu_counter(1);
        let p = [0.0; 16];
        assert!(prepare(&p, 4, 2).is_none()); // under the gate
        assert!(prepare(&p, 4, 3).is_none()); // dims != 2
        assert_eq!(stz_tsne_gpu_counter(1), before); // neither is a fallback
        let mut out = [0.0; 16];
        assert!(!build_p(&p, 4, 0, 30.0, &mut out, true)); // d = 0: not a shape
        assert!(!build_p(&p, 3, 1, 30.0, &mut out, true)); // n < 4
        assert!(!build_p(&p, 4, 1, 30.0, &mut out, false)); // under the gate
        assert_eq!(stz_tsne_gpu_counter(1), before);
    }

    #[test]
    fn the_gate_reads_whole_numbers_and_clamps_at_one() {
        let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(tsne_gpu_set_min_n(f64::NAN), Ok(1));
        assert_eq!(stz_tsne_gpu_min_n(), 1.0);
        assert_eq!(tsne_gpu_set_min_n(-7.0), Ok(1));
        assert_eq!(stz_tsne_gpu_min_n(), 1.0);
        assert!(tsne_gpu_set_min_n(2.5).is_err());
        assert!(tsne_gpu_set_min_n(f64::INFINITY).is_err());
        assert_eq!(tsne_gpu_set_min_n(700.0), Ok(1));
        assert_eq!(stz_tsne_gpu_min_n(), 700.0);
        MIN_N.store(500, Ordering::SeqCst);
        assert_eq!(stz_tsne_gpu_counter(-1), 0.0);
        assert_eq!(stz_tsne_gpu_counter(4), 0.0);
    }

    /// The figures are the Zig's: its own lines, compiled and hashed by Zig 0.15.2 (std.hash.Fnv1a_64).
    #[test]
    fn the_kernels_are_the_zigs_byte_for_byte() {
        assert_eq!((WGSL_QSUM.len(), fnv(WGSL_QSUM)), (1054, 0x72ad_bd8e_c4f7_ec41), "WGSL_QSUM");
        assert_eq!((WGSL_REDUCE.len(), fnv(WGSL_REDUCE)), (774, 0x2871_f1b8_4145_eb90), "WGSL_REDUCE");
        assert_eq!((WGSL_GRAD.len(), fnv(WGSL_GRAD)), (1828, 0xdafa_7463_a023_d3aa), "WGSL_GRAD");
        assert_eq!((WGSL_PROWS.len(), fnv(WGSL_PROWS)), (2772, 0x2cfe_ff51_28aa_2cc4), "WGSL_PROWS");
        assert_eq!((WGSL_PSYM.len(), fnv(WGSL_PSYM)), (717, 0x457f_8694_7fea_51f6), "WGSL_PSYM");
    }
}
