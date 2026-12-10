//! `kmeans_gpu.zig` at stzlib 9f08c4dec (lines 1-268; its test block is the first unit test below): GS7, Lloyd's k-means
//! assignment on the device, a silent seam inside cluster.kmeansRun -- and BIT FOR BIT the CPU's answer: the device
//! assigns every point (one thread per point, the points transposed, four centroids per pass, the argmin fused) and
//! keeps the runner-up; a point whose two best are within f32's error bound of each other (or tied) is FLAGGED, and the
//! CPU resolves every flagged point in f64 with cluster's own nearest_centroid and runs the update with cluster's own
//! update_centroids. The device only ever sees f32 copies of the CPU's f64 centroids. One submit and one readback per
//! iteration; the gate is on the WORK of an iteration, n * k * d. Any refusal drops to the CPU loop and is COUNTED.
//! With the bridge's names of this file (ring_bridge_stats.zig): kmeansgpusetminwork, kmeansgpuminwork,
//! kmeansgpucounter, kmeansgpucountersreset, kmeansgpurun.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! THE STATS LIBRARY'S DEVICE is tsne_gpu's (`super::tsne_gpu::ensure_device`), asked only past the gate. The WGSL
//! kernel is the Zig's byte for byte (the unit test checks it against the Zig's by length and FNV-1a).
//!
//! Differences from the Zig:
//! * the gate (kmeansgpusetminwork) is read by the stats input rule: @max(w, 1) as the Zig applies it (NaN and anything
//!   under 1 are 1), then a fraction is refused (Zig truncates it), and an infinity or a number past a u64 is refused
//!   (Zig stops the host);
//! * the work n * d * k saturates at the top of a u64 (the Zig's multiplication stops the host past it): a shape that
//!   large reaches any gate;
//! * a device answer that is no cluster of 1..k, a flagged index past n, a size past a u32 or a usize, an iteration
//!   count past an i32, or a slice shorter than its shape is a COUNTED refusal and the CPU loop answers, where the Zig
//!   stops the host or reads past the slice: none is reachable from cluster.kmeansRun, whose shapes are its own;
//! * kmeansgpurun refuses a point that is not finite: the device computes in f32 WGSL, where NaN and the infinities
//!   give indeterminate values, and the CPU's own argmin sends a NaN point to cluster 1 -- an answer that looks valid
//!   (the Zig answers it); the shape checks come first and answer 0 as the Zig does.

use super::cluster;
use super::gpu_verify::{
    self as verify, Owned, dispatch, f32_bytes, new_buffer, try_vec, u32_bytes, u32s_of, whole_u64,
};
use super::tsne_gpu;
use crate::lists::{self, Reply};
use crate::numeric::f64_of;
use std::ffi::c_int;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use stz_gpucore::gpu;
use stz_gpucore::num::{f32_of, f64_of_u64};
use stz_seam::{Answer, RppVal};

/// The gate on the work of one iteration, n * k * d (64 M terms: the CALL wins from about 100 M per iteration on the
/// RTX 3050). Explicitly settable.
static MIN_WORK: AtomicU64 = AtomicU64::new(64_000_000);

/// iterations whose assignment ran on the device
pub const C_ITERS_GPU: usize = 0;
/// eligible runs the device could not serve
pub const C_FALLBACK: usize = 1;
/// runs served end to end by the device
pub const C_RUNS_GPU: usize = 2;
/// points f32 could not certify, resolved by the CPU in f64
pub const C_RESOLVED: usize = 3;

static COUNTERS: Mutex<[f64; 4]> = Mutex::new([0.0; 4]);

fn counters() -> MutexGuard<'static, [f64; 4]> {
    COUNTERS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn count(i: usize, v: f64) {
    if let Some(c) = counters().get_mut(i) {
        *c += v;
    }
}

pub fn stz_kmeans_gpu_set_min_work(wf: f64) -> Result<(), String> {
    MIN_WORK.store(whole_u64(wf.max(1.0), "the gate")?, Ordering::SeqCst);
    Ok(())
}

pub fn stz_kmeans_gpu_min_work() -> f64 {
    f64_of_u64(MIN_WORK.load(Ordering::SeqCst))
}

pub fn stz_kmeans_gpu_counter(i: i32) -> f64 {
    usize::try_from(i).ok().and_then(|i| counters().get(i).copied()).unwrap_or(0.0)
}

pub fn stz_kmeans_gpu_counters_reset() {
    *counters() = [0.0; 4];
}

// ---- the kernel ----------------------------------------------------------------------------------------------------------

const MAX_K: usize = 1024;
const MAX_D: usize = 4096;

// xt is the points TRANSPOSED (t * n + i): for a fixed t the threads of a warp read consecutive words. cent is k4 rows
// of d, the rows past k padded with 3e38 so their distance is +inf and they never win nor flag.
const WGSL_ASSIGN: &str = concat!(
    "struct StzTile { xoff : u32, p0 : u32, p1 : u32, p2 : u32 }\n@group(0) @binding(0) var<uniform> tile : StzTile;\n",
    r"struct P { n : u32, d : u32, k4 : u32, k : u32 }
@group(0) @binding(1) var<uniform> p : P;
@group(0) @binding(2) var<storage, read> xt : array<f32>;
@group(0) @binding(3) var<storage, read> cent : array<f32>;
@group(0) @binding(4) var<storage, read_write> asg : array<u32>;
@group(0) @binding(5) var<storage, read_write> amb : array<u32>;
@group(0) @binding(6) var<storage, read_write> cnt : array<atomic<u32>>;
@compute @workgroup_size(256)
fn main(@builtin(workgroup_id) wid : vec3<u32>, @builtin(local_invocation_id) lid : vec3<u32>) {
  let i = (wid.x + tile.xoff) * 256u + lid.x;
  let n = p.n;
  let d = p.d;
  if (i >= n) { return; }
  var best = 0u;
  var bd = 3.0e38;
  var sd = 3.0e38;
  for (var c0 = 0u; c0 < p.k4; c0 = c0 + 4u) {
    var a0 = 0.0;
    var a1 = 0.0;
    var a2 = 0.0;
    var a3 = 0.0;
    let b0 = c0 * d;
    for (var t = 0u; t < d; t = t + 1u) {
      let xv = xt[t * n + i];
      let e0 = xv - cent[b0 + t];
      let e1 = xv - cent[b0 + d + t];
      let e2 = xv - cent[b0 + 2u * d + t];
      let e3 = xv - cent[b0 + 3u * d + t];
      a0 = a0 + e0 * e0;
      a1 = a1 + e1 * e1;
      a2 = a2 + e2 * e2;
      a3 = a3 + e3 * e3;
    }
    if (a0 < bd) { sd = bd; bd = a0; best = c0; } else if (a0 < sd) { sd = a0; }
    if (a1 < bd) { sd = bd; bd = a1; best = c0 + 1u; } else if (a1 < sd) { sd = a1; }
    if (a2 < bd) { sd = bd; bd = a2; best = c0 + 2u; } else if (a2 < sd) { sd = a2; }
    if (a3 < bd) { sd = bd; bd = a3; best = c0 + 3u; } else if (a3 < sd) { sd = a3; }
  }
  asg[i] = best + 1u;
  // f32 cannot certify a margin inside its accumulated rounding: d terms,
  // each within 2^-24 of a value up to the larger distance, twice over
  let thr = f32(d) * 2.4e-7 * (bd + sd);
  if (p.k > 1u && sd - bd <= thr) {
    let slot = atomicAdd(&cnt[0], 1u);
    amb[slot] = i;
  }
}"
);

static K_ASSIGN: AtomicI64 = AtomicI64::new(0);

fn kernel() -> i64 {
    if K_ASSIGN.load(Ordering::SeqCst) == 0 {
        K_ASSIGN.store(gpu::stz_gpu_kernel_compile(WGSL_ASSIGN.as_bytes()), Ordering::SeqCst);
    }
    K_ASSIGN.load(Ordering::SeqCst)
}

/// Eligibility without a device: the work of one iteration reaches the gate, and the shapes the kernel takes.
pub fn eligible(n: usize, d: usize, k: usize) -> bool {
    if n < 2 || d == 0 || d > MAX_D || k == 0 || k > MAX_K || k > n {
        return false;
    }
    let wide = |x: usize| u64::try_from(x).unwrap_or(u64::MAX);
    let work = wide(n).saturating_mul(wide(d)).saturating_mul(wide(k));
    work >= MIN_WORK.load(Ordering::SeqCst)
}

/// Run Lloyd's iterations with the assignment on the device, from the seeded `centroids` (k*d, f64): fills `assign`
/// (1-based) and the final centroids -- both the CPU's bits -- and returns the CPU's iteration count. `counts` is the
/// k-entry scratch the CPU update needs. None = the CPU loop, as before; a refusal after eligibility is counted.
/// `force` is a guard's door past the gate.
#[allow(clippy::too_many_arguments)]
pub fn run(
    points: &[f64],
    n: usize,
    d: usize,
    k: usize,
    max_iter: usize,
    centroids: &mut [f64],
    assign: &mut [i32],
    counts: &mut [usize],
    force: bool,
) -> Option<i32> {
    if max_iter == 0 {
        return None;
    }
    if !force && !eligible(n, d, k) {
        return None;
    }
    if force && (n < 2 || d == 0 || d > MAX_D || k == 0 || k > MAX_K || k > n) {
        return None;
    }
    if !tsne_gpu::ensure_device() {
        return refuse();
    }

    let k4 = k.div_ceil(4) * 4;
    let sizes = (|| {
        let (nd, kd, k4d) = (n.checked_mul(d)?, k.checked_mul(d)?, k4.checked_mul(d)?);
        Some((nd, kd, nd.checked_mul(4)?, k4d.checked_mul(4)?, n.checked_mul(4)?, k4d))
    })();
    let Some((nd, kd, nd4, k4d4, n4, k4d)) = sizes else {
        return refuse();
    };
    if points.len() < nd || centroids.len() < kd || assign.len() < n || counts.len() < k {
        return refuse();
    }
    let Some(mut xt) = try_vec(nd, 0f32) else {
        return refuse();
    };
    for i in 0..n {
        for t in 0..d {
            xt[t * n + i] = f32_of(points[i * d + t]);
        }
    }
    let Some(mut cf) = try_vec(k4d, 3.0e38f32) else {
        return refuse();
    };

    let b_x = Owned(new_buffer(nd4));
    let b_c = Owned(new_buffer(k4d4));
    let b_a = Owned(new_buffer(n4));
    let b_amb = Owned(new_buffer(n4));
    let b_cnt = Owned(new_buffer(16));
    if b_x.0 == 0 || b_c.0 == 0 || b_a.0 == 0 || b_amb.0 == 0 || b_cnt.0 == 0 {
        return refuse();
    }
    if gpu::stz_gpu_buffer_write(b_x.0, &f32_bytes(&xt)) != gpu::OK {
        return refuse();
    }
    drop(xt);
    if kernel() == 0 {
        return refuse();
    }
    let _ = verify::stz_gpu_wake(400.0);

    assign[..n].fill(0);
    let (Ok(nu), Ok(du), Ok(k4u), Ok(ku)) = (u32::try_from(n), u32::try_from(d), u32::try_from(k4), u32::try_from(k))
    else {
        return refuse();
    };
    let params = u32_bytes(&[nu, du, k4u, ku]);
    let groups = n.div_ceil(256);
    let zero = u32_bytes(&[0, 0, 0, 0]);
    let mut iters: i32 = 0;
    for it in 0..max_iter {
        let Ok(this) = i32::try_from(it + 1) else {
            return refuse_mid();
        };
        iters = this;
        // the CPU's f64 centroids, as f32, to the device; the assignment back
        for (o, &v) in cf.iter_mut().zip(&centroids[..kd]) {
            *o = f32_of(v);
        }
        if gpu::stz_gpu_buffer_write(b_c.0, &f32_bytes(&cf)) != gpu::OK {
            return refuse_mid();
        }
        if gpu::stz_gpu_buffer_write(b_cnt.0, &zero) != gpu::OK {
            return refuse_mid();
        }
        let _ = gpu::stz_gpu_batch_begin();
        let st = dispatch(K_ASSIGN.load(Ordering::SeqCst), &params, &[b_x.0, b_c.0, b_a.0, b_amb.0, b_cnt.0], groups);
        let _ = gpu::stz_gpu_batch_end();
        if st != gpu::OK {
            return refuse_mid();
        }
        let (rs, word) = gpu::stz_gpu_buffer_read(b_cnt.0, 16);
        if rs != gpu::OK {
            return refuse_mid();
        }
        let (rs, ab) = gpu::stz_gpu_buffer_read(b_a.0, n4);
        if rs != gpu::OK {
            return refuse_mid();
        }
        let mut af = u32s_of(&ab);
        let flagged = u32s_of(&word).first().copied().unwrap_or(0);
        let n_amb = usize::try_from(flagged).unwrap_or(usize::MAX).min(n);
        if n_amb > 0 {
            let (rs, mb) = gpu::stz_gpu_buffer_read(b_amb.0, n_amb * 4);
            if rs != gpu::OK {
                return refuse_mid();
            }
            // the points f32 could not certify: the CPU's rule, in f64
            for pi in u32s_of(&mb) {
                let Some(i) = usize::try_from(pi).ok().filter(|&i| i < n) else {
                    return refuse_mid();
                };
                let c = cluster::nearest_centroid(&points[i * d..(i + 1) * d], centroids, d, k);
                let Ok(c1) = u32::try_from(c + 1) else {
                    return refuse_mid();
                };
                af[i] = c1;
            }
            count(C_RESOLVED, f64_of(n_amb));
        }
        count(C_ITERS_GPU, 1.0);
        let mut changed = false;
        for (i, &v) in af.iter().enumerate() {
            // a cluster of 1..k, which the device answers by construction; anything else is a refusal
            let Some(a1) = i32::try_from(v).ok().filter(|&a| a >= 1 && usize::try_from(a).is_ok_and(|a| a <= k)) else {
                return refuse_mid();
            };
            if assign[i] != a1 {
                assign[i] = a1;
                changed = true;
            }
        }
        if !changed {
            break;
        }
        cluster::update_centroids(points, n, d, k, assign, counts, centroids);
    }
    count(C_RUNS_GPU, 1.0);
    Some(iters)
}

fn refuse() -> Option<i32> {
    count(C_FALLBACK, 1.0);
    None
}

fn refuse_mid() -> Option<i32> {
    K_ASSIGN.store(0, Ordering::SeqCst);
    count(C_FALLBACK, 1.0);
    None
}

// ---- the bridge's names (ring_bridge_stats.zig) -------------------------------------------------------------------------

/// kmeansgpusetminwork(work) -> 1
pub fn kmeans_gpu_set_min_work(w: f64) -> Result<i32, String> {
    stz_kmeans_gpu_set_min_work(w)?;
    Ok(1)
}

/// kmeansgpuminwork() -> the gate, a number
pub fn kmeans_gpu_min_work() -> Result<f64, String> {
    Ok(stz_kmeans_gpu_min_work())
}

/// kmeansgpucounter(which) -> 0 iterations on the device, 1 fallbacks, 2 runs served, 3 points resolved; else 0
pub fn kmeans_gpu_counter(i: i32) -> Result<f64, String> {
    Ok(stz_kmeans_gpu_counter(i))
}

/// kmeansgpucountersreset() -> 1
pub fn kmeans_gpu_counters_reset() -> Result<i32, String> {
    stz_kmeans_gpu_counters_reset();
    Ok(1)
}

/// The bridge's answer 0.
fn zero() -> Reply {
    Reply::Value(Answer::Int(0))
}

/// kmeansgpurun(list points, n usize, d usize, k usize, max iterations usize) -> [iterations, seeded, inertia,
/// centroids (k*d), assignments (n)], StzEngineKMeansRun's shape, the iterations forced onto the device past its gate
/// (the seed scan stays the CPU's); 0 for a shape that is not one (n or d or k 0, k > n, n * d not the list's length),
/// fewer than k distinct points, or a device that refuses.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn kmeans_gpu_run(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginekmeansgpurun", args, argc, out, |a, vals| {
            a.expect(5)?;
            let Some(pts) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let k = a.usize(4)?;
            let max_iter = a.usize(5)?;
            if n == 0 || d == 0 || k == 0 || k > n || n.checked_mul(d) != Some(pts.len()) {
                return Ok(zero());
            }
            // the device computes in f32 WGSL, where NaN and the infinities are indeterminate: refused, not answered
            if let Some(v) = pts.iter().find(|v| !v.is_finite()) {
                return Err(a.refuse(format!("argument 1 holds {v}, and the device takes finite numbers only")));
            }
            // k * d <= n * d, the list's length
            let (Some(mut cent), Some(mut asg)) = (try_vec(k * d, 0.0f64), try_vec(n, 0i32)) else {
                return Ok(zero());
            };
            // the CPU's seed: the first k distinct points, in input order
            let mut seeded: usize = 0;
            let mut i = 0;
            while i < n && seeded < k {
                let row = &pts[i * d..(i + 1) * d];
                let mut dup = false;
                for c in 0..seeded {
                    let mut same = true;
                    for (x, y) in row.iter().zip(&cent[c * d..(c + 1) * d]) {
                        if x != y {
                            same = false;
                        }
                    }
                    if same {
                        dup = true;
                        break;
                    }
                }
                if !dup {
                    cent[seeded * d..(seeded + 1) * d].copy_from_slice(row);
                    seeded += 1;
                }
                i += 1;
            }
            if seeded < k {
                return Ok(zero());
            }
            let Some(mut cnt) = try_vec(k, 0usize) else {
                return Ok(zero());
            };
            let Some(iters) = run(&pts, n, d, k, max_iter, &mut cent, &mut asg, &mut cnt, true) else {
                return Ok(zero());
            };
            // the same shape as StzEngineKMeansRun: [ iters, seeded, inertia, centroids, assignments ]
            let inertia = cluster::kmeans_inertia(&pts, n, d, &cent, &asg);
            let mut ans = Vec::with_capacity(3 + cent.len() + asg.len());
            ans.push(f64::from(iters));
            ans.push(f64_of(seeded));
            ans.push(inertia);
            ans.extend_from_slice(&cent);
            ans.extend(asg.iter().map(|&v| f64::from(v)));
            Ok(Reply::numbers(ans))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::gpu_verify::tests::fnv;
    use super::*;

    /// The tests of this module touch the gate and the counters: one at a time.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn the_work_gate_refuses_without_asking_the_device_and_counts_nothing() {
        let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        stz_kmeans_gpu_counters_reset();
        let saved = MIN_WORK.load(Ordering::SeqCst);
        MIN_WORK.store(1_000_000, Ordering::SeqCst);
        assert!(!eligible(100, 4, 3)); // 1,200 terms
        assert!(eligible(100_000, 4, 3)); // 1.2 M terms
        assert!(!eligible(100_000, 4, 0)); // no clusters
        assert!(!eligible(10, 4, 11)); // more clusters than points
        let pts = [0.0, 0.0, 1.0, 1.0, 2.0, 2.0];
        let mut cent = [0.0, 0.0, 2.0, 2.0];
        let mut asg = [0i32; 3];
        let mut cnt = [0usize; 2];
        assert!(run(&pts, 3, 2, 2, 10, &mut cent, &mut asg, &mut cnt, false).is_none());
        assert!(run(&pts, 3, 2, 2, 0, &mut cent, &mut asg, &mut cnt, true).is_none()); // no iterations
        assert!(run(&pts, 3, 0, 2, 10, &mut cent, &mut asg, &mut cnt, true).is_none()); // not a shape
        assert_eq!(stz_kmeans_gpu_counter(1), 0.0);
        MIN_WORK.store(saved, Ordering::SeqCst);
    }

    #[test]
    fn the_gate_reads_whole_numbers_and_clamps_at_one() {
        let _g = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        let saved = MIN_WORK.load(Ordering::SeqCst);
        assert_eq!(kmeans_gpu_set_min_work(f64::NAN), Ok(1));
        assert_eq!(kmeans_gpu_min_work(), Ok(1.0));
        assert!(kmeans_gpu_set_min_work(0.5e9 + 0.5).is_err());
        assert!(kmeans_gpu_set_min_work(1e20).is_err());
        assert_eq!(kmeans_gpu_set_min_work(1e9), Ok(1));
        assert_eq!(kmeans_gpu_min_work(), Ok(1e9));
        MIN_WORK.store(saved, Ordering::SeqCst);
        assert_eq!(kmeans_gpu_counter(-1), Ok(0.0));
        assert_eq!(kmeans_gpu_counter(4), Ok(0.0));
    }

    /// The figures are the Zig's: its own lines, compiled and hashed by Zig 0.15.2 (std.hash.Fnv1a_64).
    #[test]
    fn the_kernel_is_the_zigs_byte_for_byte() {
        assert_eq!((WGSL_ASSIGN.len(), fnv(WGSL_ASSIGN)), (1935, 0x5b10_f3c9_1c37_9a02), "WGSL_ASSIGN");
    }
}
