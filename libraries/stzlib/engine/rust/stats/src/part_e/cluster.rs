//! STATS-SPLIT-01 part (e), k nearest neighbours and k-means, whole loops rather than per-pair calls: ported from
//! `engine/src/cluster.zig` at stzlib 9f08c4dec -- everything above its first test, line 382 -- with its five natives
//! from `ring_bridge_stats.zig` (knntopk, kmeansrun, clusterdatanew, clusterdatafree, knntopkon).
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! As in Zig: distance is similarity.zig's Euclidean (`super::similarity`), never redefined here; the k nearest are a
//! bounded stable insertion, so equal distances keep scan order (1-based indices, Ring's convention); past a work gate
//! of n * d (calibration key `cpu.topk.par_min_work`, 8,000,000) and for k up to 64 the scan runs in one chunk per
//! worker (at most 8) and a k-way merge that prefers the earlier chunk on a tie, which answers exactly what the serial
//! scan answers; k-means is Lloyd's with Ring's deterministic seeding (the first k distinct points), a strict `<` so an
//! equidistant point stays with the lower centroid, an empty cluster keeping its centroid, and the device route
//! (`super::kmeans_gpu::run`, which answers None below its gate) tried after seeding, as cluster.zig tries it.
//!
//! Differences from the Zig, recorded in the report of STATS-SPLIT-01 (e):
//! * a value that is not finite is refused in the points and the query of knntopk, clusterdatanew, knntopkon and
//!   kmeansrun: the neighbours and the clusters are an order by distance, and an infinity on both sides makes the
//!   distance NaN, after which the insertion admits no closer point (and k-means' means turn NaN);
//! * the products Zig computes unchecked and that stop the host past a usize are refused: n * d (knntopk, kmeansrun,
//!   clusterdatanew) and k * d (kmeansrun's centroids);
//! * clusterdatafree RELEASES its handle (every copy goes stale), where the Zig bridge frees the data set and leaves
//!   the handle live over freed memory; a stale handle, or one of another kind, is refused by the seam;
//! * cluster.zig's `kmeansRun` is `kmeans_run_into` here: the native `kmeans_run` (seam.decl's name) holds the name;
//! * the file-level `pub var topk_gate` is the static `TOPK_GATE`, a Mutex around calib.rs's Gate (which reads the
//!   calibration store through numeric.rs, once);
//! * a row number past i32 (2^31 rows, beyond any Haro list) saturates where Zig's @intCast stops the host, and
//!   `update_centroids` skips an assignment below 1 (never given it by k-means) where Zig stops the host;
//! * centroids a call cannot allocate answer 0, as Zig's OutOfMemory does.

use super::calib::Gate;
use super::kmeans_gpu;
use super::similarity;
use crate::lists::{self, Reply};
use crate::numeric::f64_of;
use std::ffi::c_int;
use std::sync::{Mutex, PoisonError};
use stz_seam::{Answer, Args, Refusal, RppVal};

/// The answer a Zig bridge gives with `rn(p, 0)`, or the null handle with `rcp(p, null, H)`: no result.
pub(super) fn zero() -> Reply {
    Reply::Value(Answer::Int(0))
}

/// Refuses list argument `k` when a value of it is not finite: neighbours are an order by distance, and an infinity on
/// both sides of a difference makes the distance NaN, which has no place in that order.
pub(super) fn all_finite(a: &Args, k: usize, v: &[f64]) -> Result<(), Refusal> {
    match v.iter().find(|x| !x.is_finite()) {
        Some(x) => Err(a.refuse(format!(
            "argument {k} holds {x}: a distance to a value that is not finite has no place in an order of neighbours"
        ))),
        None => Ok(()),
    }
}

/// similarity.zig's `dim: i32` for a row's length (a row past 2^31 values cannot come through a Haro list).
fn dim(len: usize) -> i32 {
    i32::try_from(len).unwrap_or(i32::MAX)
}

/// THE distance: similarity.zig's Euclidean.
fn dist(a: &[f64], b: &[f64]) -> f64 {
    similarity::stz_sim_euclidean(a, b, dim(a.len()))
}

/// A row number as Ring counts it, from 1 (saturating past i32, beyond any Haro list).
fn one_based(i: usize) -> i32 {
    i32::try_from(i + 1).unwrap_or(i32::MAX)
}

// ---- K NEAREST ------------------------------------------------------------------------------------------------------

/// cluster.zig's `topk_gate`: the work n * d from which the scan runs threaded (measured: 2.2-2.7x from 8 M).
pub static TOPK_GATE: Mutex<Gate> = Mutex::new(Gate::init(b"cpu.topk.par_min_work", 8_000_000.0));
const TOPK_WORKERS: usize = 8;
const TOPK_SCRATCH: usize = 64;

/// The stable insertion scan over one index-ordered slice; `base` converts local positions to global 1-based indices.
#[allow(clippy::too_many_arguments)]
fn scan_into(
    points: &[f64],
    n: usize,
    d: usize,
    query: &[f64],
    take: usize,
    base: usize,
    out_idx: &mut [i32],
    out_dist: &mut [f64],
) -> usize {
    let mut have = 0;
    for i in 0..n {
        let dd = dist(query, &points[i * d..][..d]);
        if have < take || dd < out_dist[have - 1] {
            let mut p = have;
            while p > 0 && out_dist[p - 1] > dd {
                p -= 1;
            }
            if have < take {
                have += 1;
            }
            let mut m = have - 1;
            while m > p {
                out_dist[m] = out_dist[m - 1];
                out_idx[m] = out_idx[m - 1];
                m -= 1;
            }
            out_dist[p] = dd;
            out_idx[p] = one_based(base + i); // Ring is 1-based
        }
    }
    have
}

/// One worker's chunk of the threaded scan.
struct TopKChunk {
    idx: Vec<i32>,
    dst: Vec<f64>,
    have: usize,
}

fn run_chunk(points: &[f64], d: usize, query: &[f64], take: usize, base: usize) -> TopKChunk {
    let mut idx = vec![0i32; take];
    let mut dst = vec![0.0f64; take];
    let have = scan_into(points, points.len() / d, d, query, take, base, &mut idx, &mut dst);
    TopKChunk { idx, dst, have }
}

/// The K nearest rows of `points` (n x d, row-major) to `query`, ascending, 1-based; answers how many were filled
/// (min(k, n)). Equal distances keep scan order.
pub fn top_k(
    points: &[f64],
    n: usize,
    d: usize,
    query: &[f64],
    k: usize,
    out_idx: &mut [i32],
    out_dist: &mut [f64],
) -> usize {
    if n == 0 || d == 0 || k == 0 {
        return 0;
    }
    let take = k.min(n);

    let gate = TOPK_GATE.lock().unwrap_or_else(PoisonError::into_inner).value_usize();
    if n.saturating_mul(d) >= gate && take <= TOPK_SCRATCH {
        let cpus = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
        let nt = TOPK_WORKERS.min(cpus);
        if nt > 1 {
            let rows = n / nt;
            let bounds = |t: usize| {
                let lo = t * rows;
                (lo, if t == nt - 1 { n } else { lo + rows })
            };
            let jobs: Vec<TopKChunk> = std::thread::scope(|s| {
                let mut pending = Vec::with_capacity(nt);
                for t in 0..nt {
                    let (lo, hi) = bounds(t);
                    let pts = &points[lo * d..hi * d];
                    // a failed spawn runs inline, as Zig's does
                    let h = std::thread::Builder::new().spawn_scoped(s, move || run_chunk(pts, d, query, take, lo));
                    pending.push(h.ok());
                }
                pending
                    .into_iter()
                    .enumerate()
                    .map(|(t, h)| {
                        let (lo, hi) = bounds(t);
                        let inline = || run_chunk(&points[lo * d..hi * d], d, query, take, lo);
                        match h {
                            Some(h) => h.join().unwrap_or_else(|_| inline()),
                            None => inline(),
                        }
                    })
                    .collect()
            });

            // k-way merge: min distance wins; on equal distance the EARLIER chunk wins, matching serial stability
            let mut pos = [0usize; TOPK_WORKERS];
            let mut have = 0;
            while have < take {
                let mut best_j = usize::MAX;
                let mut best_d = f64::INFINITY;
                for (jix, job) in jobs.iter().enumerate() {
                    if pos[jix] < job.have {
                        let dd = job.dst[pos[jix]];
                        if dd < best_d {
                            best_d = dd;
                            best_j = jix;
                        }
                    }
                }
                if best_j == usize::MAX {
                    break;
                }
                out_dist[have] = jobs[best_j].dst[pos[best_j]];
                out_idx[have] = jobs[best_j].idx[pos[best_j]];
                pos[best_j] += 1;
                have += 1;
            }
            return have;
        }
    }

    scan_into(points, n, d, query, take, 0, out_idx, out_dist)
}

// ---- K MEANS --------------------------------------------------------------------------------------------------------

/// cluster.zig's KMeansResult.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KMeansResult {
    pub iterations: i32,
    /// how many centroids were actually seeded; fewer than k means the input did not contain k distinct points
    pub seeded: usize,
}

/// cluster.zig's `kmeansRun` (renamed: the native `kmeans_run` holds the name): Lloyd's algorithm seeded with the
/// first k DISTINCT points in input order. `centroids` holds k * d, `assign` n (1-based clusters), `counts` k
/// (scratch).
#[allow(clippy::too_many_arguments)]
pub fn kmeans_run_into(
    points: &[f64],
    n: usize,
    d: usize,
    k: usize,
    max_iter: usize,
    centroids: &mut [f64],
    assign: &mut [i32],
    counts: &mut [usize],
) -> KMeansResult {
    if n == 0 || d == 0 || k == 0 || n < k {
        return KMeansResult { iterations: 0, seeded: 0 };
    }

    // seed: the first k points that are not an exact duplicate of one already taken
    let mut seeded = 0;
    let mut i = 0;
    while i < n && seeded < k {
        let p = &points[i * d..][..d];
        let mut dup = false;
        for c in 0..seeded {
            if dist(p, &centroids[c * d..][..d]) == 0.0 {
                dup = true;
                break;
            }
        }
        if !dup {
            centroids[seeded * d..][..d].copy_from_slice(p);
            seeded += 1;
        }
        i += 1;
    }
    if seeded < k {
        return KMeansResult { iterations: 0, seeded };
    }

    // GS7: the iterations on the device when the work earns it; None runs the loop below
    if let Some(gpu_iters) = kmeans_gpu::run(points, n, d, k, max_iter, centroids, assign, counts, false) {
        return KMeansResult { iterations: gpu_iters, seeded };
    }

    assign[..n].fill(0);

    let mut iters: i32 = 0;
    for it in 0..max_iter {
        iters = i32::try_from(it + 1).unwrap_or(i32::MAX);

        // assign. `<` is strict, so a point equidistant from two centroids stays with the LOWER-numbered one
        let mut changed = false;
        for pi in 0..n {
            let best1 = one_based(nearest_centroid(&points[pi * d..][..d], centroids, d, k));
            if assign[pi] != best1 {
                assign[pi] = best1;
                changed = true;
            }
        }
        if !changed {
            break;
        }

        update_centroids(points, n, d, k, assign, counts, centroids);
    }
    KMeansResult { iterations: iters, seeded }
}

/// A 1-based cluster as the index of its centroid; None below 1 (where Zig's @intCast stops the host).
fn cluster_of(a: i32) -> Option<usize> {
    usize::try_from(i64::from(a) - 1).ok()
}

/// The update: the mean of each cluster, accumulated IN the centroid array; an empty cluster keeps its value. ONE
/// definition, shared with the device route (kmeans_gpu.zig), so both routes report the same bits.
pub fn update_centroids(
    points: &[f64],
    n: usize,
    d: usize,
    k: usize,
    assign: &[i32],
    counts: &mut [usize],
    centroids: &mut [f64],
) {
    counts[..k].fill(0);
    for &a in &assign[..n] {
        if let Some(c) = cluster_of(a) {
            counts[c] += 1;
        }
    }

    for c in 0..k {
        if counts[c] > 0 {
            centroids[c * d..][..d].fill(0.0);
        }
    }
    for pc in 0..n {
        let Some(c_of) = cluster_of(assign[pc]) else {
            continue;
        };
        if counts[c_of] == 0 {
            continue;
        }
        let row = &points[pc * d..][..d];
        let dst = &mut centroids[c_of * d..][..d];
        for t in 0..d {
            dst[t] += row[t];
        }
    }
    for c in 0..k {
        if counts[c] == 0 {
            continue;
        }
        let inv = f64_of(counts[c]);
        for v in &mut centroids[c * d..][..d] {
            *v /= inv;
        }
    }
}

/// Total within-cluster squared distance: the CPU's own distance, squared, summed over the points that have a cluster.
pub fn kmeans_inertia(points: &[f64], n: usize, d: usize, centroids: &[f64], assign: &[i32]) -> f64 {
    let mut sum = 0.0;
    for i in 0..n {
        if assign[i] <= 0 {
            continue;
        }
        let Some(c) = cluster_of(assign[i]) else {
            continue;
        };
        let dd = dist(&points[i * d..][..d], &centroids[c * d..][..d]);
        sum += dd * dd;
    }
    sum
}

/// The CPU's nearest centroid for one point -- the strict `<` in index order -- shared with the device route.
pub fn nearest_centroid(p: &[f64], centroids: &[f64], d: usize, k: usize) -> usize {
    let mut best = 0;
    let mut bd = dist(p, &centroids[..d]);
    for c in 1..k {
        let dd = dist(p, &centroids[c * d..][..d]);
        if dd < bd {
            bd = dd;
            best = c;
        }
    }
    best
}

// ---- RESIDENT DATASETS ----------------------------------------------------------------------------------------------

/// cluster.zig's Dataset: n rows of d values, row-major, written once and read by every query.
pub struct Dataset {
    pub data: Vec<f64>,
    pub n: usize,
    pub d: usize,
}

impl Dataset {
    /// n rows of d zeros; refused when n * d passes a usize (Zig stops the host).
    pub fn init(n: usize, d: usize) -> Result<Dataset, String> {
        let cells = n.checked_mul(d).ok_or_else(|| format!("{n} rows of {d} values pass a usize"))?;
        Ok(Dataset { data: vec![0.0; cells], n, d })
    }
}

/// The K nearest rows of a RESIDENT data set: `top_k` given points it did not have to receive.
pub fn top_k_resident(ds: &Dataset, query: &[f64], k: usize, out_idx: &mut [i32], out_dist: &mut [f64]) -> usize {
    top_k(&ds.data, ds.n, ds.d, query, k, out_idx, out_dist)
}

/// A resident data set as it crosses the seam (the object behind clusterdatanew's handle).
pub struct ClusterData {
    ds: Dataset,
}

// ---- the natives ----------------------------------------------------------------------------------------------------

/// [index, distance, ...] for the first `got` neighbours.
fn pairs(idx: &[i32], dst: &[f64], got: usize) -> Reply {
    let mut flat = Vec::with_capacity(got * 2);
    for i in 0..got {
        flat.push(f64::from(idx[i]));
        flat.push(dst[i]);
    }
    Reply::numbers(flat)
}

/// An empty buffer that can hold `n` values without growing; None where Zig's allocator answers OutOfMemory.
fn room<T>(n: usize) -> Option<Vec<T>> {
    let mut v = Vec::new();
    v.try_reserve_exact(n).ok()?;
    Some(v)
}

/// knntopk(list points, n usize, d usize, list query, k usize) -> [index, distance, ...] ascending, 1-based; 0 for an
/// empty list, n, d or k 0, n * d not the points' length, or a query of another width than d.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn knn_top_k(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineknntopk", args, argc, out, |a, vals| {
            a.expect(5)?;
            let Some(pts) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let Some(q) = lists::numbers(a, vals, 4)? else {
                return Ok(zero());
            };
            let k = a.usize(5)?;
            if n == 0 || d == 0 || k == 0 {
                return Ok(zero());
            }
            let cells = n.checked_mul(d).ok_or_else(|| a.refuse(format!("{n} rows of {d} values pass a usize")))?;
            if pts.len() != cells || q.len() != d {
                return Ok(zero());
            }
            all_finite(a, 1, &pts)?;
            all_finite(a, 4, &q)?;
            let take = k.min(n);
            let mut idx = vec![0i32; take];
            let mut dst = vec![0.0f64; take];
            let got = top_k(&pts, n, d, &q, k, &mut idx, &mut dst);
            Ok(pairs(&idx, &dst, got))
        })
    }
}

/// kmeansrun(list points, n usize, d usize, k usize, max iterations usize) -> [iterations, seeded, inertia, the k * d
/// centroids, the n assignments (1-based)]; only the first three when fewer than k distinct points exist (seeded < k,
/// inertia 0); 0 for an empty list, n, d or k 0, n * d not the points' length, or buffers that cannot be allocated.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn kmeans_run(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginekmeansrun", args, argc, out, |a, vals| {
            a.expect(5)?;
            let Some(pts) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let k = a.usize(4)?;
            let max_iter = a.usize(5)?;
            if n == 0 || d == 0 || k == 0 {
                return Ok(zero());
            }
            let cells = n.checked_mul(d).ok_or_else(|| a.refuse(format!("{n} rows of {d} values pass a usize")))?;
            if pts.len() != cells {
                return Ok(zero());
            }
            all_finite(a, 1, &pts)?;
            let kd = k.checked_mul(d).ok_or_else(|| a.refuse(format!("{k} centroids of {d} values pass a usize")))?;
            // the bridge allocates the three buffers whatever k is; k-means touches them only when k <= n
            let (Some(mut cent), Some(mut asg), Some(mut cnt)) = (room::<f64>(kd), room::<i32>(n), room::<usize>(k))
            else {
                return Ok(zero());
            };
            if k <= n {
                cent.resize(kd, 0.0);
                asg.resize(n, 0);
                cnt.resize(k, 0);
            }
            let res = kmeans_run_into(&pts, n, d, k, max_iter, &mut cent, &mut asg, &mut cnt);

            // [ iters, seeded, inertia, centroids (k x d), assignments (n) ]; on a refusal only the header
            let whole = res.seeded == k;
            let inertia = if whole { kmeans_inertia(&pts, n, d, &cent, &asg) } else { 0.0 };
            let mut flat = vec![f64::from(res.iterations), f64_of(res.seeded), inertia];
            if whole {
                flat.extend_from_slice(&cent);
                flat.extend(asg.iter().map(|&v| f64::from(v)));
            }
            Ok(Reply::numbers(flat))
        })
    }
}

/// clusterdatanew(list points, n usize, d usize) -> a data set's handle; the null handle 0 for an empty list, n or d
/// 0, or n * d not the list's length.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn cluster_data_new(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineclusterdatanew", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(pts) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            if n == 0 || d == 0 {
                return Ok(zero());
            }
            let cells = n.checked_mul(d).ok_or_else(|| a.refuse(format!("{n} rows of {d} values pass a usize")))?;
            if pts.len() != cells {
                return Ok(zero());
            }
            all_finite(a, 1, &pts)?;
            Ok(Reply::Value(stz_seam::store(ClusterData { ds: Dataset { data: pts, n, d } }, a)?))
        })
    }
}

/// clusterdatafree(data set) -> 1, or 0 for the null handle (or a handle already released)
pub fn cluster_data_free(d: Option<ClusterData>) -> Result<i32, String> {
    Ok(i32::from(d.is_some()))
}

/// knntopkon(data set, list query, k usize) -> [index, distance, ...] ascending, 1-based; 0 for the null handle, an
/// empty list, k 0, or a query of another width than the data set's.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn knn_top_k_on(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineknntopkon", args, argc, out, |a, vals| {
            a.expect(3)?;
            let Some(cd) = a.nullable::<ClusterData>(1)? else {
                return Ok(zero());
            };
            let ds = &cd.ds;
            let Some(q) = lists::numbers(a, vals, 2)? else {
                return Ok(zero());
            };
            let k = a.usize(3)?;
            if k == 0 || q.len() != ds.d {
                return Ok(zero());
            }
            all_finite(a, 2, &q)?;
            let take = k.min(ds.n);
            let mut idx = vec![0i32; take];
            let mut dst = vec![0.0f64; take];
            let got = top_k_resident(ds, &q, k, &mut idx, &mut dst);
            Ok(pairs(&idx, &dst, got))
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    #[test]
    fn a_resident_dataset_answers_exactly_as_the_passing_form_does() {
        let pts = [0.0, 0.0, 3.0, 4.0, 1.0, 0.0, 0.0, 2.0];
        let q = [0.0, 0.0];
        let (mut ia, mut da) = ([0i32; 3], [0.0; 3]);
        let na = top_k(&pts, 4, 2, &q, 3, &mut ia, &mut da);
        let mut ds = Dataset::init(4, 2).unwrap();
        ds.data.copy_from_slice(&pts);
        let (mut ib, mut db) = ([0i32; 3], [0.0; 3]);
        let nb = top_k_resident(&ds, &q, 3, &mut ib, &mut db);
        assert_eq!(na, nb);
        assert_eq!(ia, ib);
        assert_eq!(da, db);
    }

    #[test]
    fn top_k_returns_the_k_nearest_ascending() {
        let pts = [0.0, 0.0, 3.0, 4.0, 1.0, 0.0, 0.0, 2.0];
        let (mut idx, mut dst) = ([0i32; 3], [0.0; 3]);
        assert_eq!(top_k(&pts, 4, 2, &[0.0, 0.0], 3, &mut idx, &mut dst), 3);
        assert_eq!(idx, [1, 3, 4]);
        assert_eq!(dst, [0.0, 1.0, 2.0]);
    }

    #[test]
    fn top_k_ties_keep_scan_order() {
        let pts = [1.0, 0.0, 0.0, 1.0, -1.0, 0.0];
        let (mut idx, mut dst) = ([0i32; 3], [0.0; 3]);
        top_k(&pts, 3, 2, &[0.0, 0.0], 3, &mut idx, &mut dst);
        assert_eq!(idx, [1, 2, 3]);
        // and a full list keeps the earlier of two equals: the fourth point, as near as the third, does not enter
        let pts4 = [1.0, 0.0, 5.0, 5.0, 0.0, 1.0, -1.0, 0.0];
        let (mut i2, mut d2) = ([0i32; 2], [0.0; 2]);
        top_k(&pts4, 4, 2, &[0.0, 0.0], 2, &mut i2, &mut d2);
        assert_eq!(i2, [1, 3]);
    }

    #[test]
    fn top_k_with_k_larger_than_n_fills_only_n() {
        let (mut idx, mut dst) = ([0i32; 5], [0.0; 5]);
        assert_eq!(top_k(&[1.0, 2.0], 1, 2, &[0.0, 0.0], 5, &mut idx, &mut dst), 1);
    }

    #[test]
    fn kmeans_separates_two_obvious_groups() {
        let pts = [0.0, 0.0, 0.1, 0.1, 10.0, 10.0, 10.1, 10.1];
        let (mut cent, mut asg, mut cnt) = ([0.0; 4], [0i32; 4], [0usize; 2]);
        let r = kmeans_run_into(&pts, 4, 2, 2, 20, &mut cent, &mut asg, &mut cnt);
        assert_eq!(r.seeded, 2);
        assert_eq!(asg[0], asg[1]);
        assert_eq!(asg[2], asg[3]);
        assert_ne!(asg[0], asg[2]);
        // by hand: seeds (0,0) and (0.1,0.1); pass 1 takes the far pair into cluster 2, pass 2 brings (0.1,0.1) back,
        // pass 3 changes nothing
        assert_eq!(r.iterations, 3);
        assert_eq!(asg, [1, 1, 2, 2]);
        assert_eq!(cent, [0.1 / 2.0, 0.1 / 2.0, (10.0 + 10.1) / 2.0, (10.0 + 10.1) / 2.0]);
        let inertia = kmeans_inertia(&pts, 4, 2, &cent, &asg);
        assert!((inertia - 4.0 * (2.0 * 0.05 * 0.05)).abs() < 1e-12, "{inertia}");
    }

    #[test]
    fn kmeans_is_deterministic() {
        let mut pts = [0.0; 200];
        for i in 0..100 {
            pts[i * 2] = f64_of((i * 37) % 100);
            pts[i * 2 + 1] = f64_of((i * 11) % 100);
        }
        let (mut c1, mut a1, mut n1) = ([0.0; 8], [0i32; 100], [0usize; 4]);
        let (mut c2, mut a2, mut n2) = ([0.0; 8], [0i32; 100], [0usize; 4]);
        let r1 = kmeans_run_into(&pts, 100, 2, 4, 50, &mut c1, &mut a1, &mut n1);
        let r2 = kmeans_run_into(&pts, 100, 2, 4, 50, &mut c2, &mut a2, &mut n2);
        assert_eq!(r1, r2);
        assert_eq!(c1, c2);
        assert_eq!(a1, a2);
    }

    #[test]
    fn kmeans_refuses_when_there_are_not_k_distinct_points() {
        let pts = [1.0; 6];
        let (mut cent, mut asg, mut cnt) = ([0.0; 6], [0i32; 3], [0usize; 3]);
        let r = kmeans_run_into(&pts, 3, 2, 3, 10, &mut cent, &mut asg, &mut cnt);
        assert_eq!(r, KMeansResult { iterations: 0, seeded: 1 });
    }

    /// The clouds of the Zig reference run: an LCG's values, uniform in [-2, 2), or whole numbers below `quant`.
    pub(in super::super) fn lcg(len: usize, seed: u64, quant: u64) -> Vec<f64> {
        let mut s = seed;
        (0..len)
            .map(|_| {
                s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                if quant != 0 {
                    f64_of(usize::try_from((s >> 33) % quant).unwrap())
                } else {
                    f64_of(usize::try_from(s >> 11).unwrap()) / 9_007_199_254_740_992.0 * 4.0 - 2.0
                }
            })
            .collect()
    }

    /// FNV-1a over the bits of the values, as the reference run prints a long answer.
    pub(in super::super) fn fnv(bits: impl IntoIterator<Item = u64>) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in bits {
            h ^= b;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    fn fnv_i(v: &[i32]) -> u64 {
        fnv(v.iter().map(|&x| i64::from(x).cast_unsigned()))
    }

    // The answers cluster.zig gives (stzlib 9f08c4dec, Zig 0.15.2, run 2026-12-03 from a harness importing it, the
    // device route standing in as None, which the real one answers below its gate): iterations, centroids, assignments
    // and inertia to the bit, and a top k whose distances tie over and over.
    #[test]
    fn kmeans_and_top_k_are_zigs() {
        let (n, d, k) = (500, 3, 6);
        let pts = lcg(n * d, 3, 0);
        let (mut cent, mut asg, mut cnt) = (vec![0.0; k * d], vec![0i32; n], vec![0usize; k]);
        let r = kmeans_run_into(&pts, n, d, k, 100, &mut cent, &mut asg, &mut cnt);
        assert_eq!(r, KMeansResult { iterations: 10, seeded: 6 });
        assert_eq!(kmeans_inertia(&pts, n, d, &cent, &asg).to_bits(), 0x4084b846ad2f64ca);
        assert_eq!(fnv(cent.iter().map(|v| v.to_bits())), 0xbf80753909b41df4);
        assert_eq!(fnv_i(&asg), 0x7787c9eb23a160fe);
        assert_eq!(asg[..5], [1, 2, 6, 4, 5]);

        let qp = lcg(600, 8, 4);
        let (mut qc, mut qa, mut qn) = (vec![0.0; 8], vec![0i32; 300], vec![0usize; 4]);
        let rq = kmeans_run_into(&qp, 300, 2, 4, 50, &mut qc, &mut qa, &mut qn);
        assert_eq!(rq, KMeansResult { iterations: 3, seeded: 4 });
        assert_eq!(fnv(qc.iter().map(|v| v.to_bits())), 0x2382e699f0dd88d6);
        assert_eq!(fnv_i(&qa), 0xd37185296308ae4a);

        let tp = lcg(4000, 21, 6);
        let (mut ti, mut td) = ([0i32; 12], [0.0; 12]);
        assert_eq!(top_k(&tp, 1000, 4, &[2.0, 2.0, 2.0, 2.0], 12, &mut ti, &mut td), 12);
        assert_eq!(ti, [397, 9, 35, 82, 109, 612, 795, 973, 12, 100, 241, 257]);
        assert_eq!(fnv(td.iter().map(|v| v.to_bits())), 0xf915afce3eb6b131);
    }

    #[test]
    fn threaded_top_k_is_output_identical_to_serial_ties_included() {
        let (n, d) = (10_007, 4);
        let mut seed: u64 = 21;
        let pts: Vec<f64> = (0..n * d)
            .map(|_| {
                seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                f64_of(usize::try_from((seed >> 33) % 6).unwrap())
            })
            .collect();
        let q = [2.0, 2.0, 2.0, 2.0];
        let gate = || TOPK_GATE.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut ia, mut da) = ([0i32; 12], [0.0; 12]);
        gate().override_usize(usize::MAX); // force serial
        let na = top_k(&pts, n, d, &q, 12, &mut ia, &mut da);
        let (mut ib, mut db) = ([0i32; 12], [0.0; 12]);
        gate().override_usize(1); // force parallel
        let nb = top_k(&pts, n, d, &q, 12, &mut ib, &mut db);
        gate().reset();
        assert_eq!(na, nb);
        assert_eq!(ia, ib);
        assert_eq!(da, db);
    }
}
