//! `umap_gpu.zig` at stzlib 9f08c4dec (lines 1-917; its two test blocks are the first unit tests below): GS6c, UMAP's
//! sparse form on the device, a silent seam inside umap.buildGraph and umap.runSupervised -- the k nearest neighbours,
//! EXACT, one thread per row (four kernels under one contract, the variant a shape class dispatches chosen by GK2's
//! foundry under GK0's checker, kept in a table), the epoch in GATHER form (one thread per point, attraction halved per
//! endpoint, the sampling schedule stateless, negatives from a hash of (seed, epoch, edge, sample)), and GS6f, the
//! trustworthiness witness (two k-NN passes and one rank pass). The CPU is the truth: any refusal drops to it and is
//! COUNTED. With the bridge's names of this file (ring_bridge_stats.zig): umapgpusetminn, umapgpuminn,
//! umapgpusetknnminn, umapgpuknnminn, umapgpucounter, umapgpucountersreset, umapgpusettrustminn, umapgputrustminn,
//! umapknnfoundry, umapknnfoundryresult, umapknnvariantset, umapknnvariantget, umapknnvariantclear, umapknnvariantname.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! THE STATS LIBRARY'S DEVICE is tsne_gpu's (`super::tsne_gpu::ensure_device`); this module asks it, never opens its
//! own, and asks it only past its gates (the foundry, a guard's door, always asks, as the Zig's does). The WGSL kernels
//! are the Zig's byte for byte (the unit tests check each against the Zig's by length and FNV-1a), the tile kernels'
//! texts assembled from the same pieces in the same order.
//!
//! Differences from the Zig:
//! * `prepare` takes the edges as a slice of any type that names its two ends (`EdgeEnds`; the Zig's `anytype` whose
//!   items carry `.i` and `.j`); umap's `Edge` is one;
//! * the gates (set_min_n, set_knn_min_n, set_trust_min_n) and the variant (variant_set, variant_name) are read by the
//!   stats input rule: @max(v, 1) (or @max(v, 0)) as the Zig applies it, NaN included, then a fraction is refused (Zig
//!   truncates it), and an infinity or a number past the type is refused (Zig stops the host);
//! * the foundry reads n, d, k and the mask by the same rule, at the Zig's point (after the device is asked: with no
//!   device it answers FALLBACK whatever it was given, as the Zig does), and refuses an n * 5, a buffer size or an n
//!   past a u32 that the Zig's arithmetic would overflow (Zig stops the host); its repetitions are read by
//!   stz_gpu_verify (see the foundry);
//! * an index the device answers that is no index of a u32 (the Zig's @intFromFloat stops the host), an edge whose end
//!   is past n, an edge count or a size past a u32 or a usize, an epoch past a u32, or a slice shorter than its shape
//!   is a COUNTED refusal and the CPU answers, where the Zig stops the host or reads past the slice: none is reachable
//!   from umap.zig, whose shapes and edges are its own;
//! * an allocation that fails is a counted refusal, as in the Zig;
//! * a Session also releases its buffers when it is dropped: release() is idempotent, so the caller's explicit release
//!   (the Zig's defer) and the drop are one release.

use super::device::{
    verify, Owned, compile, dispatch, f32_bytes, f32_bytes_from, f32s_of, free_buf, new_buffer, try_vec,
    u32_bytes, whole_u32, whole_usize,
};
use super::tsne_gpu;
use crate::numeric::f64_of;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_gpucore::gpu;
use stz_gpucore::num::{cut_u32, f32_of};

/// The gates. Epoch chain: the whole fit measured 2.3x at 1,000 points and 10x at 4,000; k-NN: the CPU's threaded
/// exact scan is fast below a thousand points.
static MIN_N: AtomicUsize = AtomicUsize::new(1000);
static KNN_MIN_N: AtomicUsize = AtomicUsize::new(1024);
static TRUST_MIN_N: AtomicUsize = AtomicUsize::new(1024);

/// epochs served by the device
pub const C_EPOCHS_GPU: usize = 0;
/// eligible work the device could not serve
pub const C_FALLBACK: usize = 1;
/// fits whose every epoch ran on the device
pub const C_FITS_GPU: usize = 2;
/// neighbour tables built on the device
pub const C_KNN_GPU: usize = 3;
/// tables built by a foundry-chosen variant, not the generic
pub const C_KNN_VARIANT: usize = 4;
/// trustworthiness scores computed on the device (GS6f)
pub const C_TRUST_GPU: usize = 5;

static COUNTERS: Mutex<[f64; 6]> = Mutex::new([0.0; 6]);

fn counters() -> MutexGuard<'static, [f64; 6]> {
    COUNTERS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn count(i: usize, v: f64) {
    if let Some(c) = counters().get_mut(i) {
        *c += v;
    }
}

pub fn stz_umap_gpu_set_min_n(nf: f64) -> Result<(), String> {
    MIN_N.store(whole_usize(nf.max(1.0), "the gate")?, Ordering::SeqCst);
    Ok(())
}

pub fn stz_umap_gpu_min_n() -> f64 {
    f64_of(MIN_N.load(Ordering::SeqCst))
}

pub fn stz_umap_gpu_set_knn_min_n(nf: f64) -> Result<(), String> {
    KNN_MIN_N.store(whole_usize(nf.max(1.0), "the gate")?, Ordering::SeqCst);
    Ok(())
}

pub fn stz_umap_gpu_knn_min_n() -> f64 {
    f64_of(KNN_MIN_N.load(Ordering::SeqCst))
}

pub fn stz_umap_gpu_counter(i: i32) -> f64 {
    usize::try_from(i).ok().and_then(|i| counters().get(i).copied()).unwrap_or(0.0)
}

pub fn stz_umap_gpu_counters_reset() {
    *counters() = [0.0; 6];
}

// ---- kernels -----------------------------------------------------------------------------------------------------------

macro_rules! prelude {
    () => {
        "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n"
    };
}

const KNN_MAX_K: usize = 64;
const KNN_STAGE_D: usize = 64;

// ---- the k-NN variants (GK2's foundry, here) ---------------------------------------------------------------------------
//
// Four kernels answer the same contract -- one thread per row, the k nearest by squared distance, ties to the lower
// index, one f32 output buffer [d2 (n*k) | index as f32 (n*k)] -- and only GK0's checker decides which one a shape
// class dispatches: GENERIC (every thread walks every row from global memory), TILE (a workgroup stages a tile of
// candidate rows, d <= 64), TILE4 (TILE with four candidates in flight, d <= 64), CHUNK (32 candidates x 64 dimensions
// per tile, any d up to 1024), and BROKEN (TILE with one index off by one: the checker's negative sibling, reachable
// only through the foundry's mask, never dispatchable). The insertion is ONE function shared by every kernel.

pub const KNN_GENERIC: usize = 0;
pub const KNN_TILE: usize = 1;
pub const KNN_TILE4: usize = 2;
pub const KNN_CHUNK: usize = 3;
pub const KNN_BROKEN: usize = 4;
/// variants a table may hold: 0..KNN_REAL-1
pub const KNN_REAL: usize = 4;
pub const KNN_VARIANTS: usize = 5;

macro_rules! knn_head {
    () => {
        r"struct P { n : u32, d : u32, k : u32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> x : array<f32>;
@group(0) @binding(3) var<storage, read_write> outb : array<f32>;
fn ins(bd : ptr<function, array<f32, 64>>, bi : ptr<function, array<u32, 64>>, k : u32, acc : f32, j : u32) {
  var pos = k - 1u;
  while (pos > 0u && (*bd)[pos - 1u] > acc) { (*bd)[pos] = (*bd)[pos - 1u]; (*bi)[pos] = (*bi)[pos - 1u]; pos = pos - 1u; }
  (*bd)[pos] = acc;
  (*bi)[pos] = j;
}
"
    };
}

macro_rules! knn_tail {
    () => {
        r"  if (i < n) {
    for (var s = 0u; s < k; s = s + 1u) { outb[i * k + s] = bd[s]; outb[n * k + i * k + s] = f32(bi[s]); }
  }
}"
    };
}

const WGSL_KNN_GENERIC: &str = concat!(
    prelude!(),
    knn_head!(),
    r"@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let i = (wid.x + tile.xoff) * 256u + lid.x;
  let n = p.n;
  let d = p.d;
  let k = p.k;
  var xi : array<f32, 64>;
  var bd : array<f32, 64>;
  var bi : array<u32, 64>;
  let staged = d <= 64u;
  if (i < n && staged) { for (var t = 0u; t < d; t = t + 1u) { xi[t] = x[i * d + t]; } }
  for (var s = 0u; s < k; s = s + 1u) { bd[s] = 3.0e38; bi[s] = 0u; }
  var worst = 3.0e38;
  if (i < n) {
    for (var j = 0u; j < n; j = j + 1u) {
      if (j == i) { continue; }
      var acc = 0.0;
      if (staged) {
        for (var t = 0u; t < d; t = t + 1u) { let df = xi[t] - x[j * d + t]; acc = acc + df * df; }
      } else {
        for (var t = 0u; t < d; t = t + 1u) { let df = x[i * d + t] - x[j * d + t]; acc = acc + df * df; }
      }
      if (acc < worst) { ins(&bd, &bi, k, acc, j); worst = bd[k - 1u]; }
    }
  }",
    knn_tail!()
);

// TILE and TILE4 share a body (the Zig's tileBody(four, broken)); the broken sibling is TILE with one index off
macro_rules! tile_head {
    () => {
        r"var<workgroup> tl : array<f32, 4096>;
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let i = (wid.x + tile.xoff) * 256u + lid.x;
  let n = p.n;
  let d = p.d;
  let k = p.k;
  var xi : array<f32, 64>;
  var bd : array<f32, 64>;
  var bi : array<u32, 64>;
  if (i < n) { for (var t = 0u; t < d; t = t + 1u) { xi[t] = x[i * d + t]; } }
  for (var s = 0u; s < k; s = s + 1u) { bd[s] = 3.0e38; bi[s] = 0u; }
  var worst = 3.0e38;
  let rows_per = 4096u / d;
  for (var b = 0u; b < n; b = b + rows_per) {
    let rows = min(rows_per, n - b);
    workgroupBarrier();
    for (var e = lid.x; e < rows * d; e = e + 256u) { tl[e] = x[b * d + e]; }
    workgroupBarrier();
    if (i < n) {"
    };
}

macro_rules! tile_four {
    () => {
        r"      var jj = 0u;
      for (; jj + 4u <= rows; jj = jj + 4u) {
        var a0 = 0.0; var a1 = 0.0; var a2 = 0.0; var a3 = 0.0;
        for (var t = 0u; t < d; t = t + 1u) {
          let xv = xi[t];
          let d0 = xv - tl[jj * d + t]; a0 = a0 + d0 * d0;
          let d1 = xv - tl[(jj + 1u) * d + t]; a1 = a1 + d1 * d1;
          let d2 = xv - tl[(jj + 2u) * d + t]; a2 = a2 + d2 * d2;
          let d3 = xv - tl[(jj + 3u) * d + t]; a3 = a3 + d3 * d3;
        }
        if (b + jj != i && a0 < worst) { ins(&bd, &bi, k, a0, b + jj); worst = bd[k - 1u]; }
        if (b + jj + 1u != i && a1 < worst) { ins(&bd, &bi, k, a1, b + jj + 1u); worst = bd[k - 1u]; }
        if (b + jj + 2u != i && a2 < worst) { ins(&bd, &bi, k, a2, b + jj + 2u); worst = bd[k - 1u]; }
        if (b + jj + 3u != i && a3 < worst) { ins(&bd, &bi, k, a3, b + jj + 3u); worst = bd[k - 1u]; }
      }
      for (; jj < rows; jj = jj + 1u) {"
    };
}

macro_rules! tile_one {
    () => {
        "      for (var jj = 0u; jj < rows; jj = jj + 1u) {"
    };
}

macro_rules! tile_rest {
    () => {
        r"        let j = b + jj;
        if (j == i) { continue; }
        var acc = 0.0;
        for (var t = 0u; t < d; t = t + 1u) { let df = xi[t] - tl[jj * d + t]; acc = acc + df * df; }
        if (acc < worst) { ins(&bd, &bi, k, acc, j); worst = bd[k - 1u]; }
      }
    }
  }"
    };
}

macro_rules! tile_broken {
    () => {
        "  if (i == 0u) { bi[k - 1u] = bi[k - 1u] + 1u; }\n"
    };
}

const WGSL_KNN_TILE: &str = concat!(prelude!(), knn_head!(), tile_head!(), tile_one!(), tile_rest!(), knn_tail!());
const WGSL_KNN_TILE4: &str = concat!(prelude!(), knn_head!(), tile_head!(), tile_four!(), tile_rest!(), knn_tail!());
const WGSL_KNN_BROKEN: &str =
    concat!(prelude!(), knn_head!(), tile_head!(), tile_one!(), tile_rest!(), tile_broken!(), knn_tail!());

const WGSL_KNN_CHUNK: &str = concat!(
    prelude!(),
    knn_head!(),
    r"var<workgroup> tl : array<f32, 2048>;
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let i = (wid.x + tile.xoff) * 256u + lid.x;
  let n = p.n;
  let d = p.d;
  let k = p.k;
  var bd : array<f32, 64>;
  var bi : array<u32, 64>;
  for (var s = 0u; s < k; s = s + 1u) { bd[s] = 3.0e38; bi[s] = 0u; }
  var worst = 3.0e38;
  let irow = min(i, n - 1u) * d;
  for (var b = 0u; b < n; b = b + 32u) {
    let rows = min(32u, n - b);
    var acc : array<f32, 32>;
    for (var r = 0u; r < 32u; r = r + 1u) { acc[r] = 0.0; }
    for (var c0 = 0u; c0 < d; c0 = c0 + 64u) {
      let cl = min(64u, d - c0);
      workgroupBarrier();
      for (var e = lid.x; e < rows * cl; e = e + 256u) { let r = e / cl; let t = e - r * cl; tl[r * 64u + t] = x[(b + r) * d + c0 + t]; }
      workgroupBarrier();
      for (var t = 0u; t < cl; t = t + 1u) {
        let xv = x[irow + c0 + t];
        for (var r = 0u; r < 32u; r = r + 1u) { let df = xv - tl[r * 64u + t]; acc[r] = acc[r] + df * df; }
      }
    }
    if (i < n) {
      for (var r = 0u; r < 32u; r = r + 1u) {
        let j = b + r;
        if (r < rows && j != i && acc[r] < worst) { ins(&bd, &bi, k, acc[r], j); worst = bd[k - 1u]; }
      }
    }
  }",
    knn_tail!()
);

const KNN_NAMES: [&[u8]; KNN_VARIANTS] = [b"generic", b"tile", b"tile4", b"chunk", b"broken"];

fn knn_source(v: usize) -> &'static str {
    match v {
        KNN_TILE => WGSL_KNN_TILE,
        KNN_TILE4 => WGSL_KNN_TILE4,
        KNN_CHUNK => WGSL_KNN_CHUNK,
        KNN_BROKEN => WGSL_KNN_BROKEN,
        _ => WGSL_KNN_GENERIC,
    }
}

/// Can variant v answer shape (n, d, k) at all? The generic always can.
pub fn knn_variant_eligible(v: usize, n: usize, d: usize, k: usize) -> bool {
    if n < 2 || d == 0 || k == 0 || k > KNN_MAX_K || k >= n {
        return false;
    }
    match v {
        KNN_GENERIC => true,
        KNN_TILE | KNN_TILE4 | KNN_BROKEN => d <= KNN_STAGE_D,
        KNN_CHUNK => d <= 1024,
        _ => false,
    }
}

// the variant table: a decision per shape class (n-class, d-class, k-class), written only by the foundry's verdict or
// an explicit set; the broken variant can never enter it
struct KnnVariantEntry {
    cn: u8,
    cd: u8,
    ck: u8,
    v: u8,
}

static VARIANT_TABLE: Mutex<Vec<KnnVariantEntry>> = Mutex::new(Vec::new());

fn table() -> MutexGuard<'static, Vec<KnnVariantEntry>> {
    VARIANT_TABLE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn find_knn_variant(cn: u8, cd: u8, ck: u8) -> Option<u8> {
    table().iter().find(|e| e.cn == cn && e.cd == cd && e.ck == ck).map(|e| e.v)
}

/// Record variant `vf` for the shape class of (nf, df, kf): OK, or BAD_ARG for a variant the table may not hold.
pub fn stz_umap_knn_variant_set(nf: f64, df: f64, kf: f64, vf: f64) -> Result<i32, String> {
    let v = whole_usize(vf.max(0.0), "the variant")?;
    if v >= KNN_REAL {
        return Ok(gpu::BAD_ARG);
    }
    let vb = u8::try_from(v).map_err(|_| format!("the variant {v} has no place in the table"))?;
    let (cn, cd, ck) = (gpu::shape_class(nf), gpu::shape_class(df), gpu::shape_class(kf));
    let mut t = table();
    if let Some(e) = t.iter_mut().find(|e| e.cn == cn && e.cd == cd && e.ck == ck) {
        e.v = vb;
        return Ok(gpu::OK);
    }
    t.push(KnnVariantEntry { cn, cd, ck, v: vb });
    Ok(gpu::OK)
}

pub fn stz_umap_knn_variant_get(nf: f64, df: f64, kf: f64) -> f64 {
    find_knn_variant(gpu::shape_class(nf), gpu::shape_class(df), gpu::shape_class(kf)).map_or(0.0, f64::from)
}

pub fn stz_umap_knn_variant_clear() {
    table().clear();
}

/// The variant's name; "" past the variants.
pub fn stz_umap_knn_variant_name(vf: f64) -> Result<&'static [u8], String> {
    let v = whole_usize(vf.max(0.0), "the variant")?;
    Ok(KNN_NAMES.get(v).copied().unwrap_or(b""))
}

/// The variant the table names for this shape, degraded to the generic when it cannot answer the shape (a table row
/// from another k, say).
fn knn_variant_for(n: usize, d: usize, k: usize) -> usize {
    let Some(v) = find_knn_variant(gpu::shape_class(f64_of(n)), gpu::shape_class(f64_of(d)), gpu::shape_class(f64_of(k)))
    else {
        return KNN_GENERIC;
    };
    let v = usize::from(v);
    if v < KNN_REAL && knn_variant_eligible(v, n, d, k) {
        return v;
    }
    KNN_GENERIC
}

const WGSL_STEP: &str = concat!(
    prelude!(),
    r"struct P { n : u32, dims : u32, epoch : u32, neg : u32, alpha : f32, a : f32, b : f32, rep : f32, seed : u32, p0 : u32, p1 : u32, p2 : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> yin : array<f32>;
@group(0) @binding(3) var<storage, read_write> yout : array<f32>;
@group(0) @binding(4) var<storage, read> off : array<u32>;
@group(0) @binding(5) var<storage, read> incq : array<u32>;
@group(0) @binding(6) var<storage, read> ince : array<u32>;
@group(0) @binding(7) var<storage, read> eps : array<f32>;
fn mix(v0 : u32) -> u32 {
  var v = v0;
  v = v ^ (v >> 16u); v = v * 0x85EBCA6Bu;
  v = v ^ (v >> 13u); v = v * 0xC2B2AE35u;
  v = v ^ (v >> 16u);
  return v;
}
fn clip4(v : f32) -> f32 { return clamp(v, -4.0, 4.0); }
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let pt = (wid.x + tile.xoff) * 256u + lid.x;
  let n = p.n;
  let dims = p.dims;
  if (pt >= n) { return; }
  var yp : array<f32, 4>;
  var acc : array<f32, 4>;
  for (var t = 0u; t < dims; t = t + 1u) { yp[t] = yin[pt * dims + t]; acc[t] = 0.0; }
  let te = f32(p.epoch);
  let a = p.a;
  let b = p.b;
  let alpha = p.alpha;
  let c1 = off[pt + 1u];
  for (var c = off[pt]; c < c1; c = c + 1u) {
    let e = ince[c];
    let qr = incq[c];
    let q = qr & 0x7FFFFFFFu;
    let is_i = (qr >> 31u) == 1u;
    let ep = eps[e];
    if (floor((te + 1.0) / ep) <= floor(te / ep)) { continue; }
    var d2 = 0.0;
    for (var t = 0u; t < dims; t = t + 1u) { let df = yp[t] - yin[q * dims + t]; d2 = d2 + df * df; }
    if (d2 > 0.0) {
      let gc = (-2.0 * a * b * pow(d2, b - 1.0)) / (a * pow(d2, b) + 1.0);
      for (var t = 0u; t < dims; t = t + 1u) { acc[t] = acc[t] + clip4(gc * (yp[t] - yin[q * dims + t])) * alpha * 0.5; }
    }
    if (is_i) {
      for (var s = 0u; s < p.neg; s = s + 1u) {
        let kk = mix(p.seed ^ mix(p.epoch * 0x9E3779B9u + e * 0x85EBCA6Bu + s * 0x27D4EB2Fu + 0x165667B1u)) % n;
        if (kk == pt || kk == q) { continue; }
        var dk = 0.0;
        for (var t = 0u; t < dims; t = t + 1u) { let df = yp[t] - yin[kk * dims + t]; dk = dk + df * df; }
        var gr = 4.0;
        if (dk > 0.0) { gr = (2.0 * p.rep * b) / ((0.001 + dk) * (a * pow(dk, b) + 1.0)); }
        for (var t = 0u; t < dims; t = t + 1u) { acc[t] = acc[t] + clip4(gr * (yp[t] - yin[kk * dims + t])) * alpha; }
      }
    }
  }
  for (var t = 0u; t < dims; t = t + 1u) { yout[pt * dims + t] = yp[t] + acc[t]; }
}"
);

/// The k-NN kernels' params: KnnParams { n, d, k, pad }; None when a size passes a u32 (the Zig's @intCast stops the
/// host there).
fn knn_params(n: usize, d: usize, k: usize) -> Option<Vec<u8>> {
    let (n, d, k) = (u32::try_from(n).ok()?, u32::try_from(d).ok()?, u32::try_from(k).ok()?);
    Some(u32_bytes(&[n, d, k, 0]))
}

// compiled once per device life; a failed dispatch forgets them so the next caller recompiles (the kernel table is
// reset by a Shutdown)
struct Kernels {
    knn: [i64; KNN_VARIANTS],
    step: i64,
    trust: i64,
}

static KERNELS: Mutex<Kernels> = Mutex::new(Kernels { knn: [0; KNN_VARIANTS], step: 0, trust: 0 });

fn kernels() -> MutexGuard<'static, Kernels> {
    KERNELS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn kernel_knn(v: usize) -> i64 {
    let cached = kernels().knn.get(v).copied().unwrap_or(0);
    if cached != 0 {
        return cached;
    }
    let id = compile(knn_source(v));
    if let Some(slot) = kernels().knn.get_mut(v) {
        *slot = id;
    }
    id
}

fn kernel_step() -> i64 {
    let cached = kernels().step;
    if cached != 0 {
        return cached;
    }
    let id = compile(WGSL_STEP);
    kernels().step = id;
    id
}

fn forget_kernels() {
    let mut k = kernels();
    k.knn = [0; KNN_VARIANTS];
    k.step = 0;
}

fn groups(n: usize) -> usize {
    n.div_ceil(256)
}

// ---- k-NN ----------------------------------------------------------------------------------------------------------------

/// Exact k nearest neighbours on the device: idx_out (n*k, self excluded, nearest first, ties to the lower index) and
/// dist_out (TRUE distances, as umap.zig's contract wants). false = the CPU scans, as before; a refusal after
/// eligibility is counted. `force` is a guard's door past the gate.
pub fn knn(x: &[f64], n: usize, d: usize, k: usize, idx_out: &mut [u32], dist_out: &mut [f64], force: bool) -> bool {
    if n < 2 || d == 0 || k == 0 || k > KNN_MAX_K || k >= n {
        return false;
    }
    if !force && n < KNN_MIN_N.load(Ordering::SeqCst) {
        return false;
    }
    if !tsne_gpu::ensure_device() {
        return refuse();
    }
    let sizes = n.checked_mul(d).and_then(|nd| Some((nd, nd.checked_mul(4)?, n.checked_mul(k)?)));
    let Some((nd, nd4, nk)) = sizes else {
        return refuse();
    };
    let Some(nk8) = nk.checked_mul(8) else {
        return refuse();
    };
    if idx_out.len() < nk || dist_out.len() < nk {
        return refuse();
    }
    let Some(xf) = x.get(..nd).and_then(f32_bytes_from) else {
        return refuse();
    };
    let b_x = Owned(new_buffer(nd4));
    let b_o = Owned(new_buffer(nk8));
    if b_x.0 == 0 || b_o.0 == 0 {
        return refuse();
    }
    if gpu::stz_gpu_buffer_write(b_x.0, &xf) != gpu::OK {
        return refuse();
    }
    let v = knn_variant_for(n, d, k);
    let kern = kernel_knn(v);
    if kern == 0 {
        return refuse();
    }
    let _ = verify::stz_gpu_wake(400.0);
    let Some(params) = knn_params(n, d, k) else {
        return refuse();
    };
    if dispatch(kern, &params, &[b_x.0, b_o.0], groups(n)) != gpu::OK {
        forget_kernels();
        return refuse();
    }
    let (rs, ob) = gpu::stz_gpu_buffer_read(b_o.0, nk8);
    if rs != gpu::OK {
        return refuse();
    }
    let outf = f32s_of(&ob);
    for i in 0..nk {
        dist_out[i] = f64::from(outf[i]).sqrt();
        match cut_u32(f64::from(outf[nk + i]), "a neighbour's index") {
            Ok(j) => idx_out[i] = j,
            Err(_) => return refuse(),
        }
    }
    count(C_KNN_GPU, 1.0);
    if v != KNN_GENERIC {
        count(C_KNN_VARIANT, 1.0);
    }
    true
}

// ---- the foundry for the k-NN --------------------------------------------------------------------------------------------

/// real variants beyond the generic
pub const F_COUNT: usize = 0;
pub const F_REF_GPU_MS: usize = 1;
pub const F_REF_WALL_MS: usize = 2;
/// 0 = the generic stays
pub const F_WINNER: usize = 3;
pub const F_WINNER_RATIO: usize = 4;
pub const F_CLOCKS: usize = 5;
pub const F_HIDDEN_N: usize = 6;
/// per variant v: F_BASE + v*5 + {0 verified (-2 not asked, -1 not eligible, 0 refused, 1), 1 gpu_ms, 2 wall_ms,
/// 3 ratio_gpu, 4 ratio_wall}
pub const F_BASE: usize = 8;
pub const F_STRIDE: usize = 5;
pub const F_SLOTS: usize = F_BASE + KNN_VARIANTS * F_STRIDE;
pub const MARGIN: f64 = 1.3;

static FOUNDRY: Mutex<[f64; F_SLOTS]> = Mutex::new([0.0; F_SLOTS]);

fn foundry() -> MutexGuard<'static, [f64; F_SLOTS]> {
    FOUNDRY.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn stz_umap_knn_foundry_result(idx: i32) -> f64 {
    usize::try_from(idx).ok().and_then(|i| foundry().get(i).copied()).unwrap_or(0.0)
}

fn fill_lcg(id: i64, count: usize, seed: u32) -> bool {
    let Some(mut host) = try_vec(count, 0f32) else {
        return false;
    };
    let mut r: u32 = seed;
    for v in host.iter_mut() {
        r = r.wrapping_mul(1664525).wrapping_add(1013904223);
        // r >> 8 is below 2^24: exact as an f32
        *v = f32_of(f64::from(r >> 8)) / 16777216.0;
    }
    gpu::stz_gpu_buffer_write(id, &f32_bytes(&host)) == gpu::OK
}

/// Enumerate the k-NN variants at shape (n, d, k) under GK0's checker: each against the GENERIC on the same device
/// buffers at this shape and at a hidden one (a different, odd, tile-uneven n with different data), timed on the GPU
/// clock with the device awake; the winner, if it clears the margin, lands in F_WINNER -- the caller records it.
/// `mask` selects variants (bit v); 0 = every real one. The verdicts are slots. Refused (Err) where the Zig's
/// @intFromFloat or its arithmetic stops the host.
pub fn stz_umap_knn_foundry(nf: f64, df: f64, kf: f64, reps: f64, maskf: f64) -> Result<i32, String> {
    *foundry() = [0.0; F_SLOTS];
    if !tsne_gpu::ensure_device() {
        return Ok(gpu::FALLBACK);
    }
    let n = whole_usize(nf, "n")?;
    let d = whole_usize(df, "d")?;
    let k = whole_usize(kf, "k")?;
    if !knn_variant_eligible(KNN_GENERIC, n, d, k) {
        return Ok(gpu::BAD_ARG);
    }
    let mut mask = whole_u32(maskf, "the mask")?;
    if mask == 0 {
        // bits 1..KNN_REAL-1
        mask = (1u32 << KNN_REAL) - 2;
    }
    let past = || format!("the shape n = {n}, d = {d}, k = {k} passes the sizes a buffer can name");
    let n2 = (k + 1).max((n.checked_mul(5).ok_or_else(past)? / 7) | 1);
    {
        let mut f = foundry();
        f[F_COUNT] = f64_of(KNN_REAL - 1);
        f[F_HIDDEN_N] = f64_of(n2);
    }
    let _ = verify::stz_gpu_wake(400.0);

    let sizes = (|| {
        let (nd, nk2, n2d, n2k2) = (n.checked_mul(d)?, n.checked_mul(k)?.checked_mul(2)?, n2.checked_mul(d)?, n2.checked_mul(k)?.checked_mul(2)?);
        Some((nd, nk2, n2d, n2k2, nd.checked_mul(4)?, nk2.checked_mul(4)?, n2d.checked_mul(4)?, n2k2.checked_mul(4)?))
    })();
    let (nd, nk2, n2d, n2k2, b0, b1, b2, b3) = sizes.ok_or_else(past)?;
    let ids = [new_buffer(b0), new_buffer(b1), new_buffer(b2), new_buffer(b3)];
    let _owned = ids.map(Owned);
    if ids.contains(&0) {
        return Ok(gpu::GPU_ERROR);
    }
    if !fill_lcg(ids[0], nd, 777) {
        return Ok(gpu::GPU_ERROR);
    }
    if !fill_lcg(ids[2], n2d, 99991) {
        return Ok(gpu::GPU_ERROR);
    }
    let kref = kernel_knn(KNN_GENERIC);
    if kref == 0 {
        return Ok(gpu::GPU_ERROR);
    }
    let pa = knn_params(n, d, k).ok_or_else(past)?;
    let pb = knn_params(n2, d, k).ok_or_else(past)?;
    let ids_a = [ids[0], ids[1]];
    let ids_b = [ids[2], ids[3]];
    // the band: an index that differs is off by >= 1.0; distances differ by f32 accumulation only, and scale with d
    let band = 1e-4 * f64_of(d);
    let mut best_v: usize = 0;
    let mut best_ratio: f64 = 1.0;
    for v in 1..KNN_VARIANTS {
        let base = F_BASE + v * F_STRIDE;
        if mask & (1u32 << v) == 0 {
            foundry()[base] = -2.0;
            continue;
        }
        if !knn_variant_eligible(v, n, d, k) {
            foundry()[base] = -1.0;
            continue;
        }
        let kv = kernel_knn(v);
        if kv == 0 {
            return Ok(gpu::GPU_ERROR);
        }
        let (ga, gb) = (f64_of(groups(n)), f64_of(groups(n2)));
        // the repetitions come from the caller of umapknnfoundry and are read by the stats input rule, at the point
        // where this library's own port of the checker read them (after its gates, which no call from here fails:
        // the device is up, both kernels compiled, two buffers and 16 bytes of params a shape, no count 0): a
        // fraction is refused (the Zig truncates it), NaN or anything under 3 is 3 (@max(reps, 3)), an infinity or a
        // number past a size is refused (the Zig stops the host). The shared checker cuts a fraction instead.
        let nreps = whole_usize(reps.max(3.0), "the repetitions")?;
        let shape_a = verify::Shape { params: &pa, ids: &ids_a, n: f64_of(nk2), wx_ref: ga, wx_cand: ga };
        let shape_b = verify::Shape { params: &pb, ids: &ids_b, n: f64_of(n2k2), wx_ref: gb, wx_cand: gb };
        let st = verify::stz_gpu_verify(kref, kv, &shape_a, &shape_b, f64_of(nreps), band)?;
        if st != gpu::OK {
            return Ok(st);
        }
        let verdict = verify::result(verify::R_VERDICT);
        let clocks = verify::result(verify::R_CLOCKS);
        let (ref_wall, ref_gpu) =
            (verify::result(verify::R_REF_MS), verify::result(verify::R_REF_GPU_MS));
        let mut f = foundry();
        f[F_CLOCKS] = clocks;
        f[F_REF_WALL_MS] = ref_wall;
        f[F_REF_GPU_MS] = ref_gpu;
        // the verdict slot holds a whole number from 0 to 6
        if verdict != f64::from(verify::V_VERIFIED) {
            // refused: never a winner
            f[base] = 0.0;
            continue;
        }
        f[base] = 1.0;
        f[base + 1] = verify::result(verify::R_CAND_GPU_MS);
        f[base + 2] = verify::result(verify::R_CAND_MS);
        f[base + 3] = verify::result(verify::R_SPEEDUP_GPU);
        f[base + 4] = verify::result(verify::R_SPEEDUP);
        let ratio = if clocks >= 2.0 { f[base + 3] } else { f[base + 4] };
        if v < KNN_REAL && ratio > best_ratio {
            best_ratio = ratio;
            best_v = v;
        }
    }
    let mut f = foundry();
    f[F_WINNER] = if best_v != 0 && best_ratio >= MARGIN { f64_of(best_v) } else { 0.0 };
    f[F_WINNER_RATIO] = best_ratio;
    Ok(gpu::OK)
}

fn refuse() -> bool {
    count(C_FALLBACK, 1.0);
    false
}

// ---- the trustworthiness witness on the device ------------------------------------------------------------------------
//
// Two passes of the k-NN kernel (the input, the embedding) and one RANK pass: one thread per (point, embedding-
// neighbour slot). A neighbour also in the input's k set costs nothing; otherwise its input rank is one more than the
// count of points nearer under the kernel's tie rule (equal distance: the lower index is nearer), and the penalty is
// rank - k. The n*k penalties come back and are summed here in f64.

const WGSL_TRUST_RANK: &str = concat!(
    prelude!(),
    r"struct P { n : u32, d : u32, k : u32, pad : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> x : array<f32>;
@group(0) @binding(3) var<storage, read> kin : array<f32>;
@group(0) @binding(4) var<storage, read> kem : array<f32>;
@group(0) @binding(5) var<storage, read_write> pen : array<f32>;
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let t = (wid.x + tile.xoff) * 256u + lid.x;
  let n = p.n;
  let d = p.d;
  let k = p.k;
  if (t >= n * k) { return; }
  let i = t / k;
  let j = u32(kem[n * k + t]);
  for (var s = 0u; s < k; s = s + 1u) {
    if (u32(kin[n * k + i * k + s]) == j) { pen[t] = 0.0; return; }
  }
  var dj = 0.0;
  for (var q = 0u; q < d; q = q + 1u) { let df = x[i * d + q] - x[j * d + q]; dj = dj + df * df; }
  var count = 0u;
  for (var l = 0u; l < n; l = l + 1u) {
    if (l == i || l == j) { continue; }
    var dl = 0.0;
    for (var q = 0u; q < d; q = q + 1u) { let df = x[i * d + q] - x[l * d + q]; dl = dl + df * df; }
    if (dl < dj || (dl == dj && l < j)) { count = count + 1u; }
  }
  pen[t] = f32(count + 1u) - f32(k);
}"
);

pub fn stz_umap_gpu_set_trust_min_n(nf: f64) -> Result<(), String> {
    TRUST_MIN_N.store(whole_usize(nf.max(1.0), "the gate")?, Ordering::SeqCst);
    Ok(())
}

pub fn stz_umap_gpu_trust_min_n() -> f64 {
    f64_of(TRUST_MIN_N.load(Ordering::SeqCst))
}

/// One k-NN pass on the device into `b_out` (2*n*k f32: [d2 | index]).
fn knn_into(b_x: i64, n: usize, d: usize, k: usize, b_out: i64) -> bool {
    let kern = kernel_knn(KNN_GENERIC);
    if kern == 0 {
        return false;
    }
    let Some(params) = knn_params(n, d, k) else {
        return false;
    };
    dispatch(kern, &params, &[b_x, b_out], groups(n)) == gpu::OK
}

/// The witness on the device; None = the CPU computes it (under the gate, no device, a shape the kernels do not take,
/// or a refusal -- counted).
pub fn trustworthiness(x: &[f64], n: usize, d: usize, y: &[f64], dims: usize, k: usize, force: bool) -> Option<f64> {
    if n < 2 || d == 0 || d > 1024 || dims == 0 || dims > 1024 || k == 0 || k > KNN_MAX_K || k >= n {
        return None;
    }
    // 2n past a usize is past 3k + 1 (k <= 64)
    if n.checked_mul(2).is_some_and(|t| t < 3 * k + 1) {
        return None;
    }
    if !force && n < TRUST_MIN_N.load(Ordering::SeqCst) {
        return None;
    }
    if !tsne_gpu::ensure_device() {
        count(C_FALLBACK, 1.0);
        return None;
    }
    let sizes = (|| {
        let (nd, ny, nk) = (n.checked_mul(d)?, n.checked_mul(dims)?, n.checked_mul(k)?);
        Some((nd, ny, nk, nd.checked_mul(4)?, ny.checked_mul(4)?, nk.checked_mul(8)?, nk.checked_mul(4)?))
    })();
    let Some((nd, ny, nk, nd4, ny4, nk8, nk4)) = sizes else {
        return refuse_t();
    };
    let Some(xf) = x.get(..nd).and_then(f32_bytes_from) else {
        return refuse_t();
    };
    let Some(yf) = y.get(..ny).and_then(f32_bytes_from) else {
        return refuse_t();
    };
    let b_x = Owned(new_buffer(nd4));
    let b_y = Owned(new_buffer(ny4));
    let b_kin = Owned(new_buffer(nk8));
    let b_kem = Owned(new_buffer(nk8));
    let b_pen = Owned(new_buffer(nk4));
    if b_x.0 == 0 || b_y.0 == 0 || b_kin.0 == 0 || b_kem.0 == 0 || b_pen.0 == 0 {
        return refuse_t();
    }
    if gpu::stz_gpu_buffer_write(b_x.0, &xf) != gpu::OK {
        return refuse_t();
    }
    if gpu::stz_gpu_buffer_write(b_y.0, &yf) != gpu::OK {
        return refuse_t();
    }
    let mut k_trust = kernels().trust;
    if k_trust == 0 {
        k_trust = compile(WGSL_TRUST_RANK);
        kernels().trust = k_trust;
    }
    if k_trust == 0 {
        return refuse_t();
    }
    let _ = verify::stz_gpu_wake(400.0);
    let _ = gpu::stz_gpu_batch_begin();
    let mut ok = knn_into(b_x.0, n, d, k, b_kin.0);
    if ok {
        ok = knn_into(b_y.0, n, dims, k, b_kem.0);
    }
    if ok {
        ok = match knn_params(n, d, k) {
            Some(params) => dispatch(k_trust, &params, &[b_x.0, b_kin.0, b_kem.0, b_pen.0], groups(nk)) == gpu::OK,
            None => false,
        };
    }
    let _ = gpu::stz_gpu_batch_end();
    if !ok {
        forget_kernels();
        kernels().trust = 0;
        return refuse_t();
    }
    let (rs, pb) = gpu::stz_gpu_buffer_read(b_pen.0, nk4);
    if rs != gpu::OK {
        return refuse_t();
    }
    let mut penalty = 0.0;
    for v in f32s_of(&pb) {
        penalty += f64::from(v);
    }
    let nf = f64_of(n);
    let kf = f64_of(k);
    count(C_TRUST_GPU, 1.0);
    Some(1.0 - 2.0 / (nf * kf * (2.0 * nf - 3.0 * kf - 1.0)) * penalty)
}

fn refuse_t() -> Option<f64> {
    count(C_FALLBACK, 1.0);
    None
}

// ---- the epoch chain --------------------------------------------------------------------------------------------------

/// An edge as prepare reads it: its two ends (the Zig's `anytype` whose items carry `.i` and `.j`).
pub trait EdgeEnds {
    fn ends(&self) -> (u32, u32);
}

impl EdgeEnds for super::umap::Edge {
    fn ends(&self) -> (u32, u32) {
        (self.i, self.j)
    }
}

pub struct Session {
    pub n: usize,
    pub dims: usize,
    pub b_y: [i64; 2],
    /// which of b_y holds the current positions
    pub cur: usize,
    pub b_off: i64,
    pub b_q: i64,
    pub b_e: i64,
    pub b_eps: i64,
    pub yf: Vec<f32>,
    pub neg: u32,
    pub a: f32,
    pub b: f32,
    pub rep: f32,
    pub seed: u32,
    pub epochs: usize,
}

impl Drop for Session {
    fn drop(&mut self) {
        release(self);
    }
}

/// The per-point incidence list of the edges: (off, incq, ince) -- for each point, the edges it touches, with the other
/// end (bit 31 set where the point is the edge's i) and the edge's index. None for an end past n, or a count past a u32.
fn incidence<E: EdgeEnds>(edges: &[E], n: usize) -> Option<(Vec<u32>, Vec<u32>, Vec<u32>)> {
    let mut off = try_vec(n.checked_add(1)?, 0u32)?;
    for e in edges {
        let (i, j) = e.ends();
        let (i, j) = (usize::try_from(i).ok()?, usize::try_from(j).ok()?);
        if i >= n || j >= n {
            return None;
        }
        off[i + 1] = off[i + 1].checked_add(1)?;
        off[j + 1] = off[j + 1].checked_add(1)?;
    }
    for i in 0..n {
        off[i + 1] = off[i + 1].checked_add(off[i])?;
    }
    let total = usize::try_from(off[n]).ok()?;
    let mut incq = try_vec(total, 0u32)?;
    let mut ince = try_vec(total, 0u32)?;
    let mut cursor = try_vec(n, 0u32)?;
    cursor.copy_from_slice(&off[..n]);
    for (ei, e) in edges.iter().enumerate() {
        let (ei32, (i, j)) = (u32::try_from(ei).ok()?, e.ends());
        let (iu, ju) = (usize::try_from(i).ok()?, usize::try_from(j).ok()?);
        let ci = usize::try_from(cursor[iu]).ok()?;
        incq[ci] = j | 0x8000_0000;
        ince[ci] = ei32;
        cursor[iu] += 1;
        let cj = usize::try_from(cursor[ju]).ok()?;
        incq[cj] = i;
        ince[cj] = ei32;
        cursor[ju] += 1;
    }
    Some((off, incq, ince))
}

/// Prepare a fit's chain: eligibility, the device, the graph resident as a per-point incidence list, the positions up.
/// `eps` is the per-edge sampling interval. None = the CPU loop, with a counted fallback when the fit WAS eligible.
#[allow(clippy::too_many_arguments)]
pub fn prepare<E: EdgeEnds>(
    edges: &[E],
    eps: &[f64],
    y: &[f64],
    n: usize,
    dims: usize,
    a: f64,
    b: f64,
    neg: usize,
    rep: f64,
    seed: u64,
    n_epochs: usize,
) -> Option<Session> {
    if dims == 0 || dims > 4 || n < MIN_N.load(Ordering::SeqCst) || edges.is_empty() {
        return None;
    }
    if !tsne_gpu::ensure_device() {
        count(C_FALLBACK, 1.0);
        return None;
    }
    let m = edges.len();
    let Some((off, incq, ince)) = incidence(edges, n) else {
        return refuse_s();
    };
    let total = incq.len();
    let Some(epsf) = eps.get(..m).and_then(f32_bytes_from) else {
        return refuse_s();
    };
    let sizes = (|| {
        let ny = n.checked_mul(dims)?;
        Some((ny, ny.checked_mul(4)?, off.len().checked_mul(4)?, total.checked_mul(4)?, m.checked_mul(4)?))
    })();
    let (Some((ny, ny4, off4, total4, m4)), Ok(negu)) = (sizes, u32::try_from(neg)) else {
        return refuse_s();
    };
    // the seed's two halves folded into one u32 (the Zig's @truncate)
    let folded = seed ^ (seed >> 32);
    let seed32 = u32::try_from(folded & 0xFFFF_FFFF).unwrap_or(0);

    let mut s = Session {
        n,
        dims,
        b_y: [new_buffer(ny4), new_buffer(ny4)],
        cur: 0,
        b_off: new_buffer(off4),
        b_q: new_buffer(total4),
        b_e: new_buffer(total4),
        b_eps: new_buffer(m4),
        yf: Vec::new(),
        neg: negu,
        a: f32_of(a),
        b: f32_of(b),
        rep: f32_of(rep),
        seed: seed32,
        epochs: n_epochs,
    };
    let mut ok = s.b_y[0] != 0
        && s.b_y[1] != 0
        && s.b_off != 0
        && s.b_q != 0
        && s.b_e != 0
        && s.b_eps != 0
        && kernel_step() != 0;
    if ok {
        ok = gpu::stz_gpu_buffer_write(s.b_off, &u32_bytes(&off)) == gpu::OK
            && gpu::stz_gpu_buffer_write(s.b_q, &u32_bytes(&incq)) == gpu::OK
            && gpu::stz_gpu_buffer_write(s.b_e, &u32_bytes(&ince)) == gpu::OK
            && gpu::stz_gpu_buffer_write(s.b_eps, &epsf) == gpu::OK;
    }
    if ok {
        s.yf = try_vec(ny, 0f32).unwrap_or_default();
        ok = !s.yf.is_empty();
    }
    if ok {
        ok = upload(&mut s, y);
    }
    if !ok {
        release(&mut s);
        count(C_FALLBACK, 1.0);
        return None;
    }
    let _ = verify::stz_gpu_wake(400.0);
    Some(s)
}

/// Positions up (the density term, or the start).
pub fn upload(s: &mut Session, y: &[f64]) -> bool {
    let Some(ny) = s.n.checked_mul(s.dims) else {
        return false;
    };
    let Some(ys) = y.get(..ny) else {
        return false;
    };
    if s.yf.len() < ny {
        return false;
    }
    for (o, &v) in s.yf.iter_mut().zip(ys) {
        *o = f32_of(v);
    }
    let cur = s.b_y.get(s.cur).copied().unwrap_or(0);
    gpu::stz_gpu_buffer_write(cur, &f32_bytes(&s.yf[..ny])) == gpu::OK
}

/// Positions down.
pub fn download(s: &mut Session, y: &mut [f64]) -> bool {
    let Some(ny4) = s.n.checked_mul(s.dims).and_then(|ny| ny.checked_mul(4)) else {
        return false;
    };
    let cur = s.b_y.get(s.cur).copied().unwrap_or(0);
    let (rs, b) = gpu::stz_gpu_buffer_read(cur, ny4);
    if rs != gpu::OK {
        return false;
    }
    s.yf = f32s_of(&b);
    for (o, &v) in y.iter_mut().zip(&s.yf) {
        *o = f64::from(v);
    }
    true
}

const BATCH_EPOCHS: usize = 256;

/// One epoch's params: StepParams { n, dims, epoch, neg, alpha, a, b, rep, seed, 0, 0, 0 }; None when a count passes
/// a u32 (the Zig's @intCast stops the host there).
fn step_params(s: &Session, t: usize, alpha: f64) -> Option<Vec<u8>> {
    let (n, dims, epoch) = (u32::try_from(s.n).ok()?, u32::try_from(s.dims).ok()?, u32::try_from(t).ok()?);
    Some(u32_bytes(&[
        n,
        dims,
        epoch,
        s.neg,
        f32_of(alpha).to_bits(),
        s.a.to_bits(),
        s.b.to_bits(),
        s.rep.to_bits(),
        s.seed,
        0,
        0,
        0,
    ]))
}

/// Run epochs [from, to) on the device, batched. false = a refusal; the caller restarts the fit on the CPU (the
/// positions are not recoverable mid-chain and a deterministic fit restarted from its seed is the same fit). Counted
/// here.
pub fn epochs(s: &mut Session, from: usize, to: usize, learning_rate: f64) -> bool {
    let mut e = from;
    while e < to {
        let stop = to.min(e.saturating_add(BATCH_EPOCHS));
        let _ = gpu::stz_gpu_batch_begin();
        let mut st = gpu::OK;
        let mut t = e;
        while t < stop && st == gpu::OK {
            let alpha = learning_rate * (1.0 - f64_of(t) / f64_of(s.epochs));
            st = match step_params(s, t, alpha) {
                Some(params) => {
                    let nxt = if s.cur == 0 { 1 } else { 0 };
                    let (from_buf, to_buf) = (s.b_y.get(s.cur).copied().unwrap_or(0), s.b_y[nxt]);
                    let r = dispatch(
                        kernel_step(),
                        &params,
                        &[from_buf, to_buf, s.b_off, s.b_q, s.b_e, s.b_eps],
                        groups(s.n),
                    );
                    if r == gpu::OK {
                        s.cur = nxt;
                    }
                    r
                }
                None => gpu::BAD_ARG,
            };
            t += 1;
        }
        let _ = gpu::stz_gpu_batch_end();
        if st != gpu::OK {
            forget_kernels();
            count(C_FALLBACK, 1.0);
            return false;
        }
        count(C_EPOCHS_GPU, f64_of(stop - e));
        e = stop;
    }
    true
}

pub fn served(_s: &mut Session) {
    count(C_FITS_GPU, 1.0);
}

pub fn release(s: &mut Session) {
    free_buf(s.b_y[0]);
    free_buf(s.b_y[1]);
    free_buf(s.b_off);
    free_buf(s.b_q);
    free_buf(s.b_e);
    free_buf(s.b_eps);
    s.b_y = [0, 0];
    s.b_off = 0;
    s.b_q = 0;
    s.b_e = 0;
    s.b_eps = 0;
    s.yf = Vec::new();
}

fn refuse_s() -> Option<Session> {
    count(C_FALLBACK, 1.0);
    None
}

// ---- the bridge's names (ring_bridge_stats.zig) -------------------------------------------------------------------------

/// umapgpusetminn(n) -> 1
pub fn umap_gpu_set_min_n(n: f64) -> Result<i32, String> {
    stz_umap_gpu_set_min_n(n)?;
    Ok(1)
}

/// umapgpuminn() -> the gate, a number
pub fn umap_gpu_min_n() -> Result<f64, String> {
    Ok(stz_umap_gpu_min_n())
}

/// umapgpusetknnminn(n) -> 1
pub fn umap_gpu_set_knn_min_n(n: f64) -> Result<i32, String> {
    stz_umap_gpu_set_knn_min_n(n)?;
    Ok(1)
}

/// umapgpuknnminn() -> the gate, a number
pub fn umap_gpu_knn_min_n() -> Result<f64, String> {
    Ok(stz_umap_gpu_knn_min_n())
}

/// umapgpucounter(which) -> 0 epochs, 1 fallbacks, 2 fits, 3 k-NN tables, 4 by a variant, 5 trustworthiness; else 0
pub fn umap_gpu_counter(i: i32) -> Result<f64, String> {
    Ok(stz_umap_gpu_counter(i))
}

/// umapgpucountersreset() -> 1
pub fn umap_gpu_counters_reset() -> Result<i32, String> {
    stz_umap_gpu_counters_reset();
    Ok(1)
}

/// umapgpusettrustminn(n) -> 1
pub fn umap_gpu_set_trust_min_n(n: f64) -> Result<i32, String> {
    stz_umap_gpu_set_trust_min_n(n)?;
    Ok(1)
}

/// umapgputrustminn() -> the gate, a number
pub fn umap_gpu_trust_min_n() -> Result<f64, String> {
    Ok(stz_umap_gpu_trust_min_n())
}

/// umapknnfoundry(n, d, k, repetitions, mask) -> a status (0 OK, 1 no device, 3 not a shape, 5 a device error)
pub fn umap_knn_foundry(n: f64, d: f64, k: f64, reps: f64, mask: f64) -> Result<i32, String> {
    stz_umap_knn_foundry(n, d, k, reps, mask)
}

/// umapknnfoundryresult(index) -> a slot of the last foundry run; 0 outside the slots
pub fn umap_knn_foundry_result(i: i32) -> Result<f64, String> {
    Ok(stz_umap_knn_foundry_result(i))
}

/// umapknnvariantset(n, d, k, variant) -> 0 OK, or 3 for a variant the table may not hold
pub fn umap_knn_variant_set(n: f64, d: f64, k: f64, v: f64) -> Result<i32, String> {
    stz_umap_knn_variant_set(n, d, k, v)
}

/// umapknnvariantget(n, d, k) -> the variant recorded for the shape class, 0 (the generic) when none is
pub fn umap_knn_variant_get(n: f64, d: f64, k: f64) -> Result<f64, String> {
    Ok(stz_umap_knn_variant_get(n, d, k))
}

/// umapknnvariantclear() -> 1
pub fn umap_knn_variant_clear() -> Result<i32, String> {
    stz_umap_knn_variant_clear();
    Ok(1)
}

/// umapknnvariantname(variant) -> its name, "" past the variants
pub fn umap_knn_variant_name(v: f64) -> Result<Vec<u8>, String> {
    Ok(stz_umap_knn_variant_name(v)?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::super::device::tests::fnv;
    use super::*;

    /// The tests of this module touch the gates, the counters and the variant table: one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    struct E {
        i: u32,
        j: u32,
    }

    impl EdgeEnds for E {
        fn ends(&self) -> (u32, u32) {
            (self.i, self.j)
        }
    }

    #[test]
    fn the_gates_refuse_without_asking_the_device_and_count_nothing() {
        let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        stz_umap_gpu_counters_reset();
        let saved = MIN_N.load(Ordering::SeqCst);
        MIN_N.store(1000, Ordering::SeqCst);
        let edges = [E { i: 0, j: 1 }];
        let eps = [1.0];
        let y = [0.0, 0.0, 1.0, 1.0];
        assert!(prepare(&edges, &eps, &y, 2, 2, 1.5, 0.8, 5, 1.0, 42, 10).is_none());
        MIN_N.store(saved, Ordering::SeqCst);
        let mut idx = [0u32; 4];
        let mut dist = [0.0; 4];
        let x = [0.0, 0.0, 1.0, 1.0, 2.0, 2.0];
        assert!(!knn(&x, 3, 2, 2, &mut idx, &mut dist, false)); // under the gate
        assert!(!knn(&x, 3, 2, 3, &mut idx, &mut dist, true)); // k >= n: not a shape the kernel takes
        assert!(trustworthiness(&x, 3, 2, &x, 2, 1, false).is_none()); // under the gate
        assert!(trustworthiness(&x, 3, 2, &x, 2, 2, true).is_none()); // 2n < 3k + 1
        assert_eq!(stz_umap_gpu_counter(1), 0.0); // C_FALLBACK: the device was never asked
    }

    #[test]
    fn the_knn_variant_table_never_holds_the_broken_sibling_and_eligibility_names_the_shapes() {
        let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        stz_umap_knn_variant_clear();
        assert_eq!(stz_umap_knn_variant_set(4096.0, 8.0, 15.0, 4.0), Ok(gpu::BAD_ARG));
        assert_eq!(stz_umap_knn_variant_set(4096.0, 8.0, 15.0, 2.0), Ok(gpu::OK));
        assert_eq!(stz_umap_knn_variant_get(4096.0, 8.0, 15.0), 2.0);
        assert_eq!(stz_umap_knn_variant_get(4096.0, 128.0, 15.0), 0.0); // another d-class
        assert!(!knn_variant_eligible(KNN_TILE, 4096, 128, 15)); // tiles stage the point: d <= 64
        assert!(knn_variant_eligible(KNN_CHUNK, 4096, 128, 15));
        assert!(!knn_variant_eligible(KNN_CHUNK, 4096, 2048, 15));
        assert_eq!(knn_variant_for(4096, 128, 15), KNN_GENERIC); // no row: the generic
        let _ = stz_umap_knn_variant_set(4096.0, 128.0, 15.0, 1.0); // a row a tile cannot honour at d = 128
        assert_eq!(knn_variant_for(4096, 128, 15), KNN_GENERIC); // degrades, never dispatches an ineligible kernel
        stz_umap_knn_variant_clear();
    }

    #[test]
    fn the_names_and_the_input_rule() {
        let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(umap_knn_variant_name(0.0), Ok(b"generic".to_vec()));
        assert_eq!(umap_knn_variant_name(4.0), Ok(b"broken".to_vec()));
        assert_eq!(umap_knn_variant_name(5.0), Ok(Vec::new()));
        assert_eq!(umap_knn_variant_name(-3.0), Ok(b"generic".to_vec())); // @max(v, 0)
        assert_eq!(umap_knn_variant_name(f64::NAN), Ok(b"generic".to_vec()));
        assert!(umap_knn_variant_name(1.5).is_err());
        assert!(umap_knn_variant_set(8.0, 8.0, 8.0, f64::INFINITY).is_err());
        assert_eq!(umap_gpu_set_knn_min_n(0.0), Ok(1));
        assert_eq!(umap_gpu_knn_min_n(), Ok(1.0));
        assert_eq!(umap_gpu_set_knn_min_n(1024.0), Ok(1));
        assert!(umap_gpu_set_trust_min_n(10.5).is_err());
        assert_eq!(umap_gpu_trust_min_n(), Ok(1024.0));
        assert_eq!(umap_knn_foundry_result(-1), Ok(0.0));
        assert_eq!(umap_knn_foundry_result(i32::try_from(F_SLOTS).unwrap_or(0)), Ok(0.0));
        assert_eq!(umap_gpu_counter(6), Ok(0.0));
    }

    /// The figures are the Zig's: its own lines, compiled and hashed by Zig 0.15.2 (std.hash.Fnv1a_64).
    #[test]
    fn the_kernels_are_the_zigs_byte_for_byte() {
        let texts: [(&str, &str, usize, u64); 7] = [
            ("WGSL_KNN_GENERIC", WGSL_KNN_GENERIC, 1694, 0x69d5_c372_f33c_2631),
            ("WGSL_KNN_TILE", WGSL_KNN_TILE, 1833, 0x0c16_5a40_6e31_ee21),
            ("WGSL_KNN_TILE4", WGSL_KNN_TILE4, 2700, 0xef8a_4af1_e817_73e9),
            ("WGSL_KNN_BROKEN", WGSL_KNN_BROKEN, 1882, 0x18ed_7bef_1431_64aa),
            ("WGSL_KNN_CHUNK", WGSL_KNN_CHUNK, 2023, 0xc8b8_91bd_06b6_990a),
            ("WGSL_STEP", WGSL_STEP, 2625, 0x52d0_8417_f0a4_4d5b),
            ("WGSL_TRUST_RANK", WGSL_TRUST_RANK, 1289, 0xecfd_9125_07dc_e3c4),
        ];
        for (name, text, len, hash) in texts {
            assert_eq!((text.len(), fnv(text)), (len, hash), "{name}");
        }
    }
}
