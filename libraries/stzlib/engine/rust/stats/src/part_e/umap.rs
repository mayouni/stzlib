//! UMAP, uniform manifold approximation and projection, ported from `engine/src/umap.zig` at stzlib 9f08c4dec (its
//! production code, lines 1-1523), function for function, with its natives from `ring_bridge_stats.zig` (umap,
//! umaptransform, umapgraphbuild, umapgraphfree, umapgraphinfo, umapgraphbuilds, umaprunongraph, umapknn).
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! The construction is the Zig's, step for step: the k nearest neighbours (the exact scan, its threaded form past the
//! calibration gate `cpu.knn.allpairs_par_min_n`, the random projection forest of `ann` from 8192 points, the device's
//! scan through `umap_gpu` past its own gate); rho and sigma per point; the sparse fuzzy union in the dense form's
//! order; the supervision that reweights the graph; the a/b curve fitted by `lbfgs`; the random start in [-10, 10)
//! from the file's xorshift64; the SGD epochs with negative sampling (on the device through `umap_gpu` when the fit
//! passes its gate, restarted on the CPU from the seed on any refusal); the density term of `density`; the
//! out-of-sample transform; and the resident graph that outlives a fit, with the process-wide count of graphs built.
//! Every power is Zig's `std.math.pow`, and every exponential and logarithm compiler_rt's `@exp`, `@log` and `@log2`,
//! all from `super::zmath`, so an exponent of the curve, a sigma, a weight or a coordinate is the Zig's to the bit.
//!
//! Mapped as the brief of part (e) maps every Zig file: `buildGraph` is `build_graph`, the allocator arguments are
//! dropped, an error union is `Result<T, String>` whose text is the Zig error's name (`TooFewPoints`, `BadNeighbors`,
//! `OutOfMemory`), a `*Result` answer is the `Result` itself, `fitAB`'s anonymous struct is the pair (a, b), and the
//! file-level vars are statics: `KNN_GATE` (a `Mutex<calib::Gate>`) and `G_GRAPH_BUILDS` (an atomic). `Edge` IS
//! `density::Edge`, re-exported: umap.zig and density.zig declare the same three fields and umap.zig casts one to the
//! other (`@ptrCast`), which in Rust is one type.
//!
//! Differences from the Zig:
//! * the threaded exact scan hands its bands of rows to its workers through a shared queue, and a worker that cannot be
//!   started leaves its bands to the others (Zig runs that band on the calling thread): every row is computed alone,
//!   so the answer is the same, index for index and bit for bit, whatever the threads;
//! * a buffer whose size the caller decides (the neighbour tables, the edges, the embedding, the transform's tables)
//!   is reserved fallibly, and a reservation refused answers `OutOfMemory`, as Zig's allocator does -- never an abort;
//! * `applyDensityRadius` keeps the centroid in a buffer of `dims`, where Zig keeps it in `[8]f64` and returns
//!   silently past 8 dimensions, leaving the density placement undone (a fixed buffer that empties an answer);
//! * a shape Zig would read past -- data shorter than n * d, labels shorter than n, more points than a u32 indexes
//!   (Zig's `@intCast` stops the host) -- answers an error here; the epochs of the density term past 2^64 (Zig's
//!   `@intFromFloat` stops the host) saturate;
//! * the natives follow the input rule of part (e): a list argument that is no list, or an item that is not a
//!   number, is refused (labels included: an empty list means none, as the library passes it); an argument the Zig
//!   bridge converts with `@intFromFloat` (n, d, k, dims, epochs, m, a seed, a label) is a whole number in its type
//!   (a fraction, NaN, a negative number or a number past the type is refused); the products n * d, n * dims, m * d,
//!   m * dims and n * k are refused past the machine's sizes (Zig stops the host); a value that is not finite is
//!   refused in the data the neighbours are found in (the distances are ORDERED, and Zig picks a point as its own
//!   neighbour among NaN distances), in min_dist and spread (Zig's fit fails and answers the fallback curve 1.577,
//!   0.895 as if it were the fit), and in a transform's a and b (Zig's steps clip to 0 and the "transform" is the
//!   start); a handle that is stale or of another kind is refused (the seam's rule).

use super::{ann, calib, density, lbfgs, umap_gpu, zmath};
use crate::lists::{self, Reply};
use crate::numeric::{f64_of, index_of};
use std::ffi::c_int;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use stz_seam::{Answer, Args, Refusal, RppVal};

/// An edge of the fuzzy graph: density.zig's Edge, which umap.zig's has the same three fields as.
pub use super::density::Edge;

/// A library answer, or the Zig error's name.
type Fallible<T> = std::result::Result<T, String>;
/// A native's step, or its refusal.
type Refused<T> = std::result::Result<T, Refusal>;

/// umap.zig's `Error`, by name.
pub const TOO_FEW_POINTS: &str = "TooFewPoints";
pub const BAD_NEIGHBORS: &str = "BadNeighbors";
pub const OUT_OF_MEMORY: &str = "OutOfMemory";
pub const DID_NOT_CONVERGE: &str = "DidNotConverge";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// the local/global dial; the reference implementation defaults to 15
    pub n_neighbors: usize,
    pub dims: usize,
    /// how tightly points may pack in the embedding
    pub min_dist: f64,
    pub spread: f64,
    pub epochs: usize,
    pub learning_rate: f64,
    /// weight on the repulsive term
    pub repulsion: f64,
    pub negative_samples: usize,
    pub seed: u64,
    /// how much to trust the labels, when any are supplied: 0 ignores them
    pub target_weight: f64,
    /// density preservation (densMAP); 0 leaves the algorithm exactly as it was
    pub density_lambda: f64,
    /// the final fraction of epochs during which the density term is active
    pub density_frac: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            n_neighbors: 15,
            dims: 2,
            min_dist: 0.1,
            spread: 1.0,
            epochs: 200,
            learning_rate: 1.0,
            repulsion: 1.0,
            negative_samples: 5,
            seed: 42,
            target_weight: 0.5,
            density_lambda: 0.0,
            density_frac: 0.3,
        }
    }
}

/// A fit.
#[derive(Clone, Debug, PartialEq)]
pub struct Result {
    /// n rows of dims
    pub embedding: Vec<f64>,
    /// the fitted curve parameters
    pub a: f64,
    pub b: f64,
    pub n: usize,
    pub dims: usize,
    /// the original-space local radius per point; empty unless density preservation was asked for
    pub local_radii: Vec<f64>,
    /// the correlation of original and embedded log-radii at the end; NaN when the term was never on
    pub density_correlation: f64,
    /// the line relating original to embedded log-radius in this map; zero slope when density was not used
    pub density_slope: f64,
    pub density_intercept: f64,
}

impl Result {
    /// Kept for the line-for-line port: the buffers are freed when the Result drops.
    pub fn deinit(&mut self) {}
}

/// umap.zig's xorshift64.
struct Rng {
    state: u64,
}

impl Rng {
    fn init(seed: u64) -> Rng {
        Rng { state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed } }
    }

    fn next(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state
    }

    /// The top 53 bits over 2^53: [0, 1).
    fn uniform(&mut self) -> f64 {
        f64_of_u64(self.next() >> 11) / 9_007_199_254_740_992.0
    }

    /// next() % n, for n >= 1.
    fn below(&mut self, n: usize) -> usize {
        let m = u64::try_from(n).unwrap_or(u64::MAX);
        usize::try_from(self.next() % m).unwrap_or(0)
    }
}

/// A u64 as the double nearest it (exact below 2^53), as @floatFromInt gives it.
fn f64_of_u64(v: u64) -> f64 {
    let hi = u32::try_from(v >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(v & 0xFFFF_FFFF).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// An edge end or a neighbour as an index.
fn ix(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// An index as the u32 a table holds; the callers have checked every index fits.
fn u32_of(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// `len` copies of `v`, reserved fallibly: OutOfMemory, as Zig's allocator answers it, when the machine refuses.
fn filled<T: Clone>(len: usize, v: T) -> Fallible<Vec<T>> {
    let mut out = Vec::new();
    out.try_reserve_exact(len).map_err(|_| String::from(OUT_OF_MEMORY))?;
    out.resize(len, v);
    Ok(out)
}

/// p * q, or OutOfMemory past the machine's sizes (a buffer of that many could never be had).
fn times(p: usize, q: usize) -> Fallible<usize> {
    p.checked_mul(q).ok_or_else(|| String::from(OUT_OF_MEMORY))
}

/// umap.zig's `sqDist`: the squared euclidean distance, summed in order. tsne.zig and ann.zig keep their own copies
/// (`tsne::sq_dist`, `ann`'s private one), as the Zig does.
pub fn sq_dist(a: &[f64], b: &[f64]) -> f64 {
    let mut s = 0.0;
    for (x, y) in a.iter().zip(b.iter()) {
        let d = x - y;
        s += d * d;
    }
    s
}

// ---- the a/b curve fit, through L-BFGS --------------------------------------------------------------------------------

struct CurveFit {
    xs: Vec<f64>,
    ys: Vec<f64>,
}

/// Least squares of 1/(1 + a*x^(2b)) against the target curve, with its analytic gradient.
fn curve_objective(c: &mut CurveFit, params: &[f64], grad: &mut [f64]) -> f64 {
    let a = params[0];
    let b = params[1];
    grad[0] = 0.0;
    grad[1] = 0.0;
    let mut loss = 0.0;
    for (&x, &y) in c.xs.iter().zip(c.ys.iter()) {
        if x <= 0.0 {
            continue;
        }
        let xp = zmath::pow(x, 2.0 * b);
        let den = 1.0 + a * xp;
        let pred = 1.0 / den;
        let r = pred - y;
        loss += r * r;
        // d(pred)/da = -x^(2b) / den^2
        grad[0] += 2.0 * r * (-xp / (den * den));
        // d(pred)/db = -a * x^(2b) * 2ln(x) / den^2
        grad[1] += 2.0 * r * (-a * xp * 2.0 * zmath::log(x) / (den * den));
    }
    loss
}

/// Fits a and b so 1/(1 + a*d^(2b)) matches "1 until min_dist, then exp decay"; answers (a, b), or the reference
/// implementation's (1.577, 0.895) when the fit leaves either not positive.
pub fn fit_ab(min_dist: f64, spread: f64) -> (f64, f64) {
    const N: usize = 300;
    let mut xs = vec![0.0; N];
    let mut ys = vec![0.0; N];
    for i in 0..N {
        let x = 3.0 * spread * f64_of(i) / f64_of(N - 1);
        xs[i] = x;
        ys[i] = if x <= min_dist { 1.0 } else { zmath::exp(-(x - min_dist) / spread) };
    }
    let mut fit = CurveFit { xs, ys };
    let mut params = [1.0, 1.0];
    let _ = lbfgs::minimize(
        curve_objective,
        &mut fit,
        &mut params,
        lbfgs::Options { max_iterations: 300, gradient_tolerance: 1e-10, ..lbfgs::Options::default() },
    );
    // a and b must stay positive for the curve to be a similarity at all (NaN included)
    if !(params[0] > 0.0) || !(params[1] > 0.0) {
        return (1.577, 0.895);
    }
    (params[0], params[1])
}

// ---- the neighbour graph ----------------------------------------------------------------------------------------------

/// From this many points the neighbours come from the projection forest (measured crossover; see umap.zig).
const ANN_MIN_N: usize = 8192;
/// Trees and seed of the approximate path.
const ANN_TREES: usize = 24;
const ANN_SEED: u64 = 0x5EED_C0FFEE;

/// Approximate k nearest neighbours via the projection forest: row-major k per point, self excluded, TRUE distances,
/// nearest first; a point the forest answers short is scanned exactly.
fn knn_approx(x: &[f64], n: usize, d: usize, k: usize, idx_out: &mut [u32], dist_out: &mut [f64]) -> Fallible<()> {
    let mut forest = ann::build(x, n, d, ANN_TREES, false, ANN_SEED)?;

    // k + 1, because a point is always its own nearest neighbour and UMAP wants the k OTHERS
    let take = n.min(k + 1);
    // at least `take`, so the forest can never come back with fewer candidates than there are slots
    let budget = take.max(k * 60);

    let mut ci = filled(take, 0u32)?;
    let mut cd = filled(take, 0.0f64)?;

    for i in 0..n {
        let got = ann::search(&mut forest, &x[i * d..i * d + d], take, budget, &mut ci, &mut cd);
        let mut slot = 0;
        for t in 0..got {
            if ix(ci[t]) == i {
                continue; // drop self
            }
            if slot >= k {
                break;
            }
            idx_out[i * k + slot] = ci[t];
            // ann reports SQUARED euclidean; this module's contract is the true distance
            dist_out[i * k + slot] = cd[t].sqrt();
            slot += 1;
        }
        if slot < k {
            let mut cand = filled(n, 0.0f64)?;
            knn_exact_row(x, n, d, k, i, &mut cand, &mut idx_out[i * k..i * k + k], &mut dist_out[i * k..i * k + k]);
        }
    }
    Ok(())
}

/// k nearest neighbours per point: the device's exact scan when it answers, the forest from ANN_MIN_N, else exact.
fn knn(x: &[f64], n: usize, d: usize, k: usize, idx_out: &mut [u32], dist_out: &mut [f64]) -> Fallible<()> {
    if umap_gpu::knn(x, n, d, k, idx_out, dist_out, false) {
        return Ok(());
    }
    if n >= ANN_MIN_N {
        return knn_approx(x, n, d, k, idx_out, dist_out);
    }
    knn_exact(x, n, d, k, idx_out, dist_out);
    Ok(())
}

/// The threaded exact scan's gate (umap.zig's `knn_gate`): from this many points the rows run on several threads.
pub static KNN_GATE: LazyLock<Mutex<calib::Gate>> =
    LazyLock::new(|| Mutex::new(calib::Gate::init(b"cpu.knn.allpairs_par_min_n", 1024.0)));
const KNN_WORKERS: usize = 8;

/// Point i's k nearest by full scan, into its own row of the tables (`idx_row`, `dist_row`, k long each).
#[allow(clippy::too_many_arguments)]
fn knn_exact_row(
    x: &[f64],
    n: usize,
    d: usize,
    k: usize,
    i: usize,
    cand: &mut [f64],
    idx_row: &mut [u32],
    dist_row: &mut [f64],
) {
    let xi = &x[i * d..i * d + d];
    for j in 0..n {
        cand[j] = if j == i { f64::INFINITY } else { sq_dist(xi, &x[j * d..j * d + d]).sqrt() };
    }
    for slot in 0..k {
        let mut best = 0;
        let mut bestv = f64::INFINITY;
        for j in 0..n {
            if cand[j] < bestv {
                bestv = cand[j];
                best = j;
            }
        }
        idx_row[slot] = u32_of(best);
        dist_row[slot] = bestv;
        cand[best] = f64::INFINITY;
    }
}

/// Exact k nearest neighbours, per point, by full scan: row-major k per point, self excluded, nearest first, ties to
/// the lower index. Past KNN_GATE the rows run on up to eight threads, each row alone, so the tables are the serial
/// ones bit for bit.
pub fn knn_exact(x: &[f64], n: usize, d: usize, k: usize, idx_out: &mut [u32], dist_out: &mut [f64]) {
    let gate = KNN_GATE.lock().unwrap_or_else(PoisonError::into_inner).value_usize();
    if n >= gate {
        let cpus = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        let nt = KNN_WORKERS.min(cpus);
        if nt > 1 {
            knn_exact_bands(x, n, d, k, nt, idx_out, dist_out);
            return;
        }
    }
    let mut cand = vec![0.0; n];
    for i in 0..n {
        knn_exact_row(x, n, d, k, i, &mut cand, &mut idx_out[i * k..i * k + k], &mut dist_out[i * k..i * k + k]);
    }
}

/// One band of rows of the threaded scan: its first row, its last + 1, and its part of each table.
type Band<'t> = (usize, usize, &'t mut [u32], &'t mut [f64]);

/// The threaded scan: the rows cut into `nt` bands of ceil(n / nt) as Zig cuts them, the bands taken from a queue by
/// up to nt threads (the calling one included), each with its own candidate buffer.
#[allow(clippy::too_many_arguments)]
fn knn_exact_bands(x: &[f64], n: usize, d: usize, k: usize, nt: usize, idx_out: &mut [u32], dist_out: &mut [f64]) {
    let per = n.div_ceil(nt);
    let mut bands: Vec<Band> = Vec::with_capacity(nt);
    let (mut irest, mut drest) = (idx_out, dist_out);
    let mut lo = 0;
    while lo < n {
        let hi = (lo + per).min(n);
        let (ib, ir) = irest.split_at_mut((hi - lo) * k);
        let (db, dr) = drest.split_at_mut((hi - lo) * k);
        bands.push((lo, hi, ib, db));
        irest = ir;
        drest = dr;
        lo = hi;
    }
    let queue = Mutex::new(bands);
    let work = || {
        let mut cand = vec![0.0; n];
        loop {
            let band = queue.lock().unwrap_or_else(PoisonError::into_inner).pop();
            let Some((lo, hi, ib, db)) = band else {
                break;
            };
            for i in lo..hi {
                let r = i - lo;
                knn_exact_row(x, n, d, k, i, &mut cand, &mut ib[r * k..r * k + k], &mut db[r * k..r * k + k]);
            }
        }
    };
    std::thread::scope(|s| {
        for _ in 1..nt {
            // a worker that cannot start leaves its share to the others
            let _ = std::thread::Builder::new().spawn_scoped(s, &work);
        }
        work();
    });
}

/// rho and sigma per point: rho the distance to the nearest neighbour, sigma binary-searched so the neighbour weights
/// sum to log2(k).
fn local_metric(dist: &[f64], n: usize, k: usize, rho: &mut [f64], sigma: &mut [f64]) {
    let target = zmath::log2(f64_of(k));
    for i in 0..n {
        let row = &dist[i * k..i * k + k];
        let mut r = 0.0;
        for &v in row {
            if v > 0.0 {
                r = v;
                break;
            }
        }
        rho[i] = r;

        let mut lo = 0.0;
        let mut hi = f64::INFINITY;
        let mut mid = 1.0;
        for _ in 0..64 {
            let mut s = 0.0;
            for &v in row {
                let dd = v - r;
                s += if dd > 0.0 { zmath::exp(-dd / mid) } else { 1.0 };
            }
            if (s - target).abs() < 1e-5 {
                break;
            }
            if s > target {
                hi = mid;
                mid = (lo + hi) / 2.0;
            } else {
                lo = mid;
                mid = if hi.is_infinite() { mid * 2.0 } else { (lo + hi) / 2.0 };
            }
        }
        sigma[i] = if mid > 1e-12 { mid } else { 1e-12 };
    }
}

// ---- supervision ------------------------------------------------------------------------------------------------------

/// Reweights the graph by the labels (the reference implementation's rule): agreeing labels unchanged, disagreeing
/// ones times exp(-2.5 / (1 - w)), an unknown (negative) label times exp(-1); then every point's edges renormalised so
/// its strongest is 1, and `wmax` the new largest weight.
fn apply_labels(edges: &mut [Edge], labels: &[i32], target_weight: f64, n: usize, wmax: &mut f64) {
    // Zig's @min(@max(w, 0), 1): a NaN weight reads as 0 -- ordinary UMAP
    let w = target_weight.max(0.0).min(1.0);
    if w <= 0.0 {
        return;
    }
    let far_dist = if w >= 1.0 { 1e12 } else { 2.5 / (1.0 - w) };
    let far_factor = zmath::exp(-far_dist);
    // @exp(-1.0) is folded by the Zig compiler to compiler_rt's exp(-1.0), the same double
    let unknown_factor = zmath::exp(-1.0);

    for e in edges.iter_mut() {
        let li = labels[ix(e.i)];
        let lj = labels[ix(e.j)];
        if li < 0 || lj < 0 {
            e.w *= unknown_factor;
        } else if li != lj {
            e.w *= far_factor;
        }
    }

    // reset local connectivity; Zig skips it when the buffer cannot be had
    let Ok(mut maxes) = filled(n, 0.0f64) else {
        return;
    };
    for e in edges.iter() {
        if e.w > maxes[ix(e.i)] {
            maxes[ix(e.i)] = e.w;
        }
        if e.w > maxes[ix(e.j)] {
            maxes[ix(e.j)] = e.w;
        }
    }
    let mut newmax = 0.0;
    for e in edges.iter_mut() {
        let m = maxes[ix(e.i)].max(maxes[ix(e.j)]);
        if m > 0.0 {
            e.w /= m;
        }
        if e.w > newmax {
            newmax = e.w;
        }
    }
    if newmax > 0.0 {
        *wmax = newmax;
    }
}

/// The fuzzy simplicial set: everything UMAP knows about the data before any layout exists.
#[derive(Clone, Debug, PartialEq)]
pub struct Graph {
    pub edges: Vec<Edge>,
    pub wmax: f64,
    /// the curve parameters fitted from min_dist and spread
    pub a: f64,
    pub b: f64,
    /// the edge weights before supervision touched them; empty when it did not
    pub raw_w: Vec<f64>,
}

impl Graph {
    /// Kept for the line-for-line port: the buffers are freed when the Graph drops.
    pub fn deinit(&mut self) {}

    /// The edge list as it stood before supervision, for the density target, written into `buf` (as long as the
    /// edges); the live edges themselves when there was no supervision to undo.
    pub fn density_edges<'a>(&'a self, buf: &'a mut [Edge]) -> &'a [Edge] {
        if self.raw_w.is_empty() {
            return &self.edges;
        }
        for (i, e) in self.edges.iter().enumerate() {
            buf[i] = Edge { i: e.i, j: e.j, w: self.raw_w[i] };
        }
        &buf[..self.edges.len()]
    }
}

/// The fuzzy union of the directed neighbour weights, sparse: for every point i, its out-neighbours (sorted by index,
/// a repeated one keeping its LAST weight) merged with the points that list i (the in-edges, ascending), every pair
/// j > i once, u = a + b - a*b. The same values in the same order as the dense form.
fn fuzzy_union_sparse(
    idx: &[u32],
    wd: &[f64],
    n: usize,
    k: usize,
    edges: &mut Vec<Edge>,
    wmax: &mut f64,
) -> Fallible<()> {
    // in-edges: for each j, the i that list it, ascending in i
    let mut off = filled(n + 1, 0usize)?;
    for i in 0..n {
        for s in 0..k {
            let j = ix(idx[i * k + s]);
            if j != i {
                off[j + 1] += 1;
            }
        }
    }
    for j in 0..n {
        off[j + 1] += off[j];
    }
    let mut src = filled(off[n], 0u32)?;
    let mut srcw = filled(off[n], 0.0f64)?;
    let mut cur = filled(n, 0usize)?;
    cur.copy_from_slice(&off[..n]);
    for i in 0..n {
        for s in 0..k {
            let j = ix(idx[i * k + s]);
            if j == i {
                continue;
            }
            src[cur[j]] = u32_of(i);
            srcw[cur[j]] = wd[i * k + s];
            cur[j] += 1;
        }
    }
    // out-row of i sorted by j (k is small; insertion)
    let mut oj = filled(k, 0u32)?;
    let mut ow = filled(k, 0.0f64)?;
    const NONE: u32 = u32::MAX;
    for i in 0..n {
        let mut cnt = 0;
        for s in 0..k {
            let j = idx[i * k + s];
            if ix(j) == i {
                continue;
            }
            let mut pos = 0;
            while pos < cnt && oj[pos] < j {
                pos += 1;
            }
            if pos < cnt && oj[pos] == j {
                ow[pos] = wd[i * k + s];
                continue;
            }
            let mut q = cnt;
            while q > pos {
                oj[q] = oj[q - 1];
                ow[q] = ow[q - 1];
                q -= 1;
            }
            oj[pos] = j;
            ow[pos] = wd[i * k + s];
            cnt += 1;
        }
        let mut po = 0;
        let mut pi = off[i];
        let pe = off[i + 1];
        while po < cnt || pi < pe {
            let jo = if po < cnt { oj[po] } else { NONE };
            let ji = if pi < pe { src[pi] } else { NONE };
            let j;
            let mut a = 0.0;
            let mut b = 0.0;
            if jo < ji {
                j = jo;
                a = ow[po];
                po += 1;
            } else if ji < jo {
                j = ji;
                b = srcw[pi];
                pi += 1;
            } else {
                j = jo;
                a = ow[po];
                b = srcw[pi];
                po += 1;
                pi += 1;
            }
            if ix(j) <= i {
                continue;
            }
            let u = a + b - a * b;
            if u > 1e-12 {
                edges.push(Edge { i: u32_of(i), j, w: u });
                if u > *wmax {
                    *wmax = u;
                }
            }
        }
    }
    Ok(())
}

/// Every graph built in this process, resident or not -- the witness that a refit built none (umap.zig's
/// `g_graph_builds`).
pub static G_GRAPH_BUILDS: AtomicU64 = AtomicU64::new(0);

/// The graph of n points of d (`x`, row-major): the neighbours, the local metric, the fuzzy union, the supervision
/// when `labels` (one per point, -1 unknown) are given, and the curve of opts.min_dist and opts.spread.
/// TooFewPoints below 3 points or with no edge; BadNeighbors unless 2 <= n_neighbors <= n - 1 (counted as a build,
/// as Zig counts it).
pub fn build_graph(x: &[f64], n: usize, d: usize, labels: Option<&[i32]>, opts: Options) -> Fallible<Graph> {
    if n < 3 {
        return Err(String::from(TOO_FEW_POINTS));
    }
    G_GRAPH_BUILDS.fetch_add(1, Ordering::Relaxed);
    if opts.n_neighbors < 2 || opts.n_neighbors > n - 1 {
        return Err(String::from(BAD_NEIGHBORS));
    }
    let k = opts.n_neighbors;
    if u32::try_from(n).is_err() {
        return Err(format!("{n} points: a neighbour table indexes at most 4294967295"));
    }
    if x.len() < times(n, d)? {
        return Err(format!("the data holds {} values where {n} points of {d} need {}", x.len(), n * d));
    }
    if labels.is_some_and(|l| l.len() < n) {
        return Err(format!("{} labels for {n} points", labels.map_or(0, <[i32]>::len)));
    }

    let nk = times(n, k)?;
    let mut idx = filled(nk, 0u32)?;
    let mut dist = filled(nk, 0.0f64)?;
    knn(x, n, d, k, &mut idx, &mut dist)?;

    let mut rho = filled(n, 0.0f64)?;
    let mut sigma = filled(n, 0.0f64)?;
    local_metric(&dist, n, k, &mut rho, &mut sigma);

    // directed weights per neighbour slot, then the fuzzy union w + w' - w*w' in sparse form
    let mut wd = filled(nk, 0.0f64)?;
    for i in 0..n {
        for s in 0..k {
            let j = ix(idx[i * k + s]);
            let dd = dist[i * k + s] - rho[i];
            wd[i * k + s] = if j == i {
                0.0
            } else if dd > 0.0 {
                zmath::exp(-dd / sigma[i])
            } else {
                1.0
            };
        }
    }

    let mut edges: Vec<Edge> = Vec::new();
    edges.try_reserve_exact(nk).map_err(|_| String::from(OUT_OF_MEMORY))?;
    let mut wmax = 0.0;
    fuzzy_union_sparse(&idx, &wd, n, k, &mut edges, &mut wmax)?;
    if edges.is_empty() {
        return Err(String::from(TOO_FEW_POINTS));
    }

    // supervision: the weights snapshot first, so supervision cannot change what "density" means
    let mut raw_w = Vec::new();
    if let Some(lab) = labels {
        raw_w = filled(edges.len(), 0.0f64)?;
        for (i, e) in edges.iter().enumerate() {
            raw_w[i] = e.w;
        }
        apply_labels(&mut edges, lab, opts.target_weight, n, &mut wmax);
    }

    let (a, b) = fit_ab(opts.min_dist, opts.spread);
    Ok(Graph { edges, wmax, a, b, raw_w })
}

pub fn run(x: &[f64], n: usize, d: usize, opts: Options) -> Fallible<Result> {
    run_supervised(x, n, d, None, opts)
}

/// UMAP with optional labels, one per point (-1 unknown); None is the ordinary fit.
pub fn run_supervised(x: &[f64], n: usize, d: usize, labels: Option<&[i32]>, opts: Options) -> Fallible<Result> {
    let graph = build_graph(x, n, d, labels, opts)?;
    run_on_graph(x, n, d, &graph, opts)
}

// ---- the graph outlives the fit (GS6d) --------------------------------------------------------------------------------

/// A graph that lives on, with the data it was built from (copied in: the engine owns what it keeps).
#[derive(Clone, Debug, PartialEq)]
pub struct ResidentGraph {
    pub x: Vec<f64>,
    pub n: usize,
    pub d: usize,
    pub k: usize,
    pub graph: Graph,
}

/// The resident UMAP graph behind a handle (umapgraphbuild, umaprunongraph, umapgraphinfo, umapgraphfree).
pub struct UmapGraph(pub ResidentGraph);

/// Builds a graph that lives on: the data copied in, the graph built once.
pub fn resident_create(x: &[f64], n: usize, d: usize, labels: Option<&[i32]>, opts: Options) -> Fallible<ResidentGraph> {
    let nd = times(n, d)?;
    if x.len() < nd {
        return Err(format!("the data holds {} values where {n} points of {d} need {nd}", x.len()));
    }
    let mut xc = filled(nd, 0.0f64)?;
    xc.copy_from_slice(&x[..nd]);
    let graph = build_graph(&xc, n, d, labels, opts)?;
    Ok(ResidentGraph { x: xc, n, d, k: opts.n_neighbors, graph })
}

/// Frees a resident graph (it drops).
pub fn resident_free(rg: ResidentGraph) {
    drop(rg);
}

/// A fit on a resident graph: the layout only. opts.n_neighbors is ignored (the graph decided it); min_dist, spread,
/// dims, epochs, seed and density are live.
pub fn run_resident(rg: &ResidentGraph, opts: Options) -> Fallible<Result> {
    run_on_graph(&rg.x, rg.n, rg.d, &rg.graph, opts)
}

/// density.zig takes the gradient's bound as a function.
fn clip_fn(v: f64) -> f64 {
    clip(v)
}

/// The layout over a graph that already exists: the curve of THIS run's min_dist and spread, the random start, the
/// sampling schedule, the device route, the density term.
pub fn run_on_graph(x: &[f64], n: usize, d: usize, graph: &Graph, opts: Options) -> Fallible<Result> {
    let dims = opts.dims;
    let edges = &graph.edges;
    let wmax = graph.wmax;
    // the curve from THIS run's settings -- the values a plain fit computed into the graph
    let (a, b) = fit_ab(opts.min_dist, opts.spread);

    let mut y = filled(times(n, dims)?, 0.0f64)?;
    let mut rng = Rng::init(opts.seed);
    for v in y.iter_mut() {
        *v = (rng.uniform() * 20.0) - 10.0;
    }

    // an edge of maximal weight is sampled every epoch; a weaker one proportionally less often
    let mut eps = filled(edges.len(), 0.0f64)?;
    let mut next_sample = filled(edges.len(), 0.0f64)?;
    for (i, e) in edges.iter().enumerate() {
        eps[i] = wmax / e.w;
        next_sample[i] = eps[i];
    }

    // ── density preservation, when asked for: the target built ONCE from this graph's pre-supervision weights ──
    let want_density = opts.density_lambda > 0.0 && n >= 3;
    let mut dens_corr = f64::NAN;
    // the epoch at which the term switches on -- see Options.density_frac
    let mut dens_start = opts.epochs;
    let mut dens_buf: Vec<Edge> = Vec::new();
    if want_density && !graph.raw_w.is_empty() {
        dens_buf = filled(edges.len(), Edge { i: 0, j: 0, w: 0.0 })?;
    }
    let dens_edges: &[Edge] = if want_density { graph.density_edges(&mut dens_buf) } else { &[] };
    let mut dens: Option<(density::Target, density::Workspace)> = None;
    if want_density {
        dens = Some((density::build_target(dens_edges, x, n, d), density::Workspace::init(n)));
        // Zig's @min(@max(frac, 0), 1): a NaN fraction reads as 0
        let frac = opts.density_frac.max(0.0).min(1.0);
        let on_for = f64_of(opts.epochs) * frac;
        // on_for is in [0, epochs]; past 2^64 (Zig stops the host) it saturates
        dens_start = opts.epochs.saturating_sub(index_of(on_for.trunc()).unwrap_or(usize::MAX));
    }

    // ── the epochs on the device, when the fit earned it (GS6c); any refusal restarts the fit on the CPU ──
    let mut on_device = false;
    if let Some(mut gs) =
        umap_gpu::prepare(&edges[..], &eps, &y, n, dims, a, b, opts.negative_samples, opts.repulsion, opts.seed, opts.epochs)
    {
        let mut ok = true;
        let mut e = 0;
        while ok && e < opts.epochs {
            let upto = if want_density && e >= dens_start {
                e + 1
            } else {
                (e + 1).max(if want_density { dens_start.min(opts.epochs) } else { opts.epochs })
            };
            ok = umap_gpu::epochs(&mut gs, e, upto, opts.learning_rate);
            if !ok {
                break;
            }
            e = upto;
            if want_density && e > dens_start {
                ok = umap_gpu::download(&mut gs, &mut y);
                if ok && let Some((target, ws)) = dens.as_mut() {
                    let alpha_e = opts.learning_rate * (1.0 - f64_of(e - 1) / f64_of(opts.epochs));
                    dens_corr = density::apply_gradient(
                        target,
                        ws,
                        dens_edges,
                        &mut y,
                        n,
                        dims,
                        opts.density_lambda,
                        alpha_e,
                        clip_fn,
                    );
                    ok = umap_gpu::upload(&mut gs, &y);
                }
            }
        }
        if ok {
            ok = umap_gpu::download(&mut gs, &mut y);
        }
        if ok {
            umap_gpu::served(&mut gs);
            on_device = true;
        } else {
            // the CPU fit, from the start: the same initial positions, the same schedule, the same negatives
            rng = Rng::init(opts.seed);
            for v in y.iter_mut() {
                *v = (rng.uniform() * 20.0) - 10.0;
            }
            next_sample.copy_from_slice(&eps);
            dens_corr = f64::NAN;
        }
        umap_gpu::release(&mut gs);
    }

    let mut epoch = if on_device { opts.epochs } else { 0 };
    while epoch < opts.epochs {
        // the step size decays to zero, which is what makes the layout settle
        let alpha = opts.learning_rate * (1.0 - f64_of(epoch) / f64_of(opts.epochs));

        for (ei, e) in edges.iter().enumerate() {
            if next_sample[ei] > f64_of(epoch + 1) {
                continue;
            }
            next_sample[ei] += eps[ei];

            let ii = ix(e.i);
            let jj = ix(e.j);
            let (io, jo) = (ii * dims, jj * dims);

            // ── attraction along the edge ──
            let mut d2 = sq_dist(&y[io..io + dims], &y[jo..jo + dims]);
            if d2 > 0.0 {
                let gc = (-2.0 * a * b * zmath::pow(d2, b - 1.0)) / (a * zmath::pow(d2, b) + 1.0);
                for t in 0..dims {
                    let g = clip(gc * (y[io + t] - y[jo + t]));
                    y[io + t] += g * alpha;
                    y[jo + t] -= g * alpha;
                }
            }

            // ── repulsion from a few random non-neighbours ──
            for _ in 0..opts.negative_samples {
                let kk = rng.below(n);
                if kk == ii || kk == jj {
                    continue;
                }
                let ko = kk * dims;
                d2 = sq_dist(&y[io..io + dims], &y[ko..ko + dims]);
                let gc = if d2 > 0.0 {
                    (2.0 * opts.repulsion * b) / ((0.001 + d2) * (a * zmath::pow(d2, b) + 1.0))
                } else {
                    // coincident points still need pushing apart, and the formula is undefined there
                    4.0
                };
                for t in 0..dims {
                    y[io + t] += clip(gc * (y[io + t] - y[ko + t])) * alpha;
                }
            }
        }

        // after the local passes: the correlation is a statistic over every point
        if want_density
            && epoch >= dens_start
            && let Some((target, ws)) = dens.as_mut()
        {
            dens_corr = density::apply_gradient(
                target,
                ws,
                dens_edges,
                &mut y,
                n,
                dims,
                opts.density_lambda,
                alpha,
                clip_fn,
            );
        }
        epoch += 1;
    }

    let mut radii_out = Vec::new();
    let (mut slope, mut intercept, mut usable) = (0.0, 0.0, false);
    if let Some((target, ws)) = dens.as_mut() {
        let mean_log = density::mean_log_radius(dens_edges, x, n, d);
        radii_out = target.radii(mean_log);
        // the correlation AFTER the last step, describing the embedding that is returned
        dens_corr = density::correlation(target, ws, dens_edges, &y, n, dims);
        let calib = density::calibrate(target, ws, dens_edges, &y, n, dims, mean_log);
        (slope, intercept, usable) = (calib.slope, calib.intercept, calib.usable);
    }

    Ok(Result {
        embedding: y,
        a,
        b,
        n,
        dims,
        local_radii: radii_out,
        density_correlation: dens_corr,
        density_slope: if usable { slope } else { 0.0 },
        density_intercept: intercept,
    })
}

// ---- transform: placing points the fit never saw ----------------------------------------------------------------------

/// Places `new_x` (m rows of d) into an existing embedding: `train_x` (n rows of d) and `train_y` (n rows of dims) are
/// the data and layout the model was fitted on, `a` and `b` its curve. Writes m * dims coordinates into `out`.
#[allow(clippy::too_many_arguments)]
pub fn transform(
    train_x: &[f64],
    train_y: &[f64],
    n: usize,
    d: usize,
    dims: usize,
    new_x: &[f64],
    m: usize,
    k: usize,
    a: f64,
    b: f64,
    epochs: usize,
    seed: u64,
    out: &mut [f64],
) -> Fallible<()> {
    transform_with_density(train_x, train_y, n, d, dims, new_x, m, k, a, b, epochs, seed, out, 0.0, 0.0, false, None)
}

/// The k nearest TRAINING rows of each new row (every training row a candidate, at distance zero included): true
/// distances, nearest first, ties to the lower index.
#[allow(clippy::too_many_arguments)]
fn nearest_training(
    train_x: &[f64],
    n: usize,
    d: usize,
    new_x: &[f64],
    m: usize,
    k: usize,
    idx: &mut [u32],
    dist: &mut [f64],
    cand: &mut [f64],
) {
    for i in 0..m {
        let xi = &new_x[i * d..i * d + d];
        for j in 0..n {
            cand[j] = sq_dist(xi, &train_x[j * d..j * d + d]).sqrt();
        }
        for slot in 0..k {
            let mut best = 0;
            let mut bestv = f64::INFINITY;
            for j in 0..n {
                if cand[j] < bestv {
                    bestv = cand[j];
                    best = j;
                }
            }
            idx[i * k + slot] = u32_of(best);
            dist[i * k + slot] = bestv;
            cand[best] = f64::INFINITY;
        }
    }
}

/// The membership weights of m rows' k neighbours under their own rho and sigma.
fn memberships(dist: &[f64], m: usize, k: usize, rho: &[f64], sigma: &[f64], w: &mut [f64]) {
    for i in 0..m {
        for t in 0..k {
            let dd = dist[i * k + t] - rho[i];
            w[i * k + t] = if dd > 0.0 { zmath::exp(-dd / sigma[i]) } else { 1.0 };
        }
    }
}

/// The neighbour tables of m new rows: their k nearest training rows, distances and membership weights. BadNeighbors
/// for an empty side or k outside 1..=n.
#[allow(clippy::type_complexity)]
fn new_rows(
    train_x: &[f64],
    n: usize,
    d: usize,
    new_x: &[f64],
    m: usize,
    k: usize,
) -> Fallible<(Vec<u32>, Vec<f64>, Vec<f64>)> {
    if n == 0 || m == 0 || k == 0 || k > n {
        return Err(String::from(BAD_NEIGHBORS));
    }
    if u32::try_from(n).is_err() {
        return Err(format!("{n} training points: a neighbour table indexes at most 4294967295"));
    }
    if train_x.len() < times(n, d)? || new_x.len() < times(m, d)? {
        return Err(format!("{n} training rows and {m} new rows of {d} need more values than were given"));
    }
    let mk = times(m, k)?;
    let mut idx = filled(mk, 0u32)?;
    let mut dist = filled(mk, 0.0f64)?;
    let mut cand = filled(n, 0.0f64)?;
    nearest_training(train_x, n, d, new_x, m, k, &mut idx, &mut dist, &mut cand);

    let mut rho = filled(m, 0.0f64)?;
    let mut sigma = filled(m, 0.0f64)?;
    local_metric(&dist, m, k, &mut rho, &mut sigma);

    let mut w = filled(mk, 0.0f64)?;
    memberships(&dist, m, k, &rho, &sigma, &mut w);
    Ok((idx, dist, w))
}

/// Transform, optionally placing each new point at the radius the fit's density line calls for (dens_on: the line's
/// slope and intercept), and writing the new points' original-space radii into `new_radii` when it is given.
#[allow(clippy::too_many_arguments)]
pub fn transform_with_density(
    train_x: &[f64],
    train_y: &[f64],
    n: usize,
    d: usize,
    dims: usize,
    new_x: &[f64],
    m: usize,
    k: usize,
    a: f64,
    b: f64,
    epochs: usize,
    seed: u64,
    out: &mut [f64],
    dens_slope: f64,
    dens_intercept: f64,
    dens_on: bool,
    new_radii: Option<&mut [f64]>,
) -> Fallible<()> {
    let (idx, dist, w) = new_rows(train_x, n, d, new_x, m, k)?;

    // start at the weighted average of the neighbours' positions
    for i in 0..m {
        let mut wsum = 0.0;
        for t in 0..dims {
            out[i * dims + t] = 0.0;
        }
        for t in 0..k {
            let j = ix(idx[i * k + t]);
            let wt = w[i * k + t];
            wsum += wt;
            for c in 0..dims {
                out[i * dims + c] += wt * train_y[j * dims + c];
            }
        }
        if wsum > 0.0 {
            for c in 0..dims {
                out[i * dims + c] /= wsum;
            }
        }
    }

    // the new points' own local radii, whether or not the correction is applied
    if let Some(nr) = new_radii {
        radii_from_neighbours(&w, &dist, m, k, nr);
    }

    if epochs == 0 {
        if dens_on {
            apply_density_radius(train_y, &idx, &w, &dist, out, m, k, dims, dens_slope, dens_intercept);
        }
        return Ok(());
    }

    let mut rng = Rng::init(seed);
    let mut wmax = 0.0;
    for &v in &w {
        if v > wmax {
            wmax = v;
        }
    }
    if wmax <= 0.0 {
        return Ok(());
    }

    let mk = m * k;
    let mut eps = filled(mk, 0.0f64)?;
    let mut next_sample = filled(mk, 0.0f64)?;
    for (i, &v) in w.iter().enumerate() {
        eps[i] = if v > 1e-12 { wmax / v } else { f64::INFINITY };
        next_sample[i] = eps[i];
    }

    for epoch in 0..epochs {
        // Zig writes 1.0 * (...): the identity
        let alpha = 1.0 - f64_of(epoch) / f64_of(epochs);
        for i in 0..m {
            let yi = &mut out[i * dims..i * dims + dims];
            for t in 0..k {
                let e = i * k + t;
                if next_sample[e] > f64_of(epoch + 1) {
                    continue;
                }
                next_sample[e] += eps[e];

                let j = ix(idx[e]);
                let yj = &train_y[j * dims..j * dims + dims];

                let mut d2 = sq_dist(yi, yj);
                if d2 > 0.0 {
                    let gc = (-2.0 * a * b * zmath::pow(d2, b - 1.0)) / (a * zmath::pow(d2, b) + 1.0);
                    // ONLY the new point moves -- the training layout IS the map
                    for c in 0..dims {
                        yi[c] += clip(gc * (yi[c] - yj[c])) * alpha;
                    }
                }

                for _ in 0..5 {
                    let kk = rng.below(n);
                    let yk = &train_y[kk * dims..kk * dims + dims];
                    d2 = sq_dist(yi, yk);
                    let mut gc = 4.0;
                    if d2 > 0.0 {
                        gc = (2.0 * b) / ((0.001 + d2) * (a * zmath::pow(d2, b) + 1.0));
                    }
                    for c in 0..dims {
                        yi[c] += clip(gc * (yi[c] - yk[c])) * alpha;
                    }
                }
            }
        }
    }

    // LAST, once the neighbourhood optimisation has settled on a direction
    if dens_on {
        apply_density_radius(train_y, &idx, &w, &dist, out, m, k, dims, dens_slope, dens_intercept);
    }
    Ok(())
}

/// Sets each new point's distance from its neighbourhood centroid c so that its embedded radius ||y - c||^2 + S (S the
/// neighbours' weighted spread about c) is what the fit's density line predicts, keeping the direction the
/// optimisation chose; the centroid itself when the neighbours are already more spread than that.
#[allow(clippy::too_many_arguments)]
fn apply_density_radius(
    train_y: &[f64],
    idx: &[u32],
    w: &[f64],
    dist: &[f64],
    out: &mut [f64],
    m: usize,
    k: usize,
    dims: usize,
    slope: f64,
    intercept: f64,
) {
    // Zig holds c in [8]f64 and returns past 8 dimensions; here c holds dims
    let mut c = vec![0.0; dims];
    for i in 0..m {
        // the weighted centroid c, and the neighbours' spread S about it
        let mut wsum = 0.0;
        c.fill(0.0);
        for t in 0..k {
            let j = ix(idx[i * k + t]);
            let wt = w[i * k + t];
            wsum += wt;
            for q in 0..dims {
                c[q] += wt * train_y[j * dims + q];
            }
        }
        if wsum <= 0.0 {
            continue;
        }
        for q in 0..dims {
            c[q] /= wsum;
        }

        let mut s_spread = 0.0;
        for t in 0..k {
            let j = ix(idx[i * k + t]);
            let mut dd = 0.0;
            for q in 0..dims {
                let diff = train_y[j * dims + q] - c[q];
                dd += diff * diff;
            }
            s_spread += w[i * k + t] * dd;
        }
        s_spread /= wsum;

        // the point's ORIGINAL radius, and what the fit's line says it should become
        let mut acc = 0.0;
        for t in 0..k {
            acc += w[i * k + t] * dist[i * k + t] * dist[i * k + t];
        }
        let r_orig = acc / wsum;
        let target = zmath::exp(intercept + slope * zmath::log(r_orig.max(1e-12)));

        let want_sq = target - s_spread;
        let mut cur = 0.0;
        for q in 0..dims {
            let diff = out[i * dims + q] - c[q];
            cur += diff * diff;
        }
        if want_sq <= 0.0 {
            for q in 0..dims {
                out[i * dims + q] = c[q];
            }
            continue;
        }
        if cur <= 1e-18 {
            // landed exactly on the centroid: push along the first axis
            out[i * dims] = c[0] + want_sq.sqrt();
            for q in 1..dims {
                out[i * dims + q] = c[q];
            }
            continue;
        }
        let scale = (want_sq / cur).sqrt();
        for q in 0..dims {
            out[i * dims + q] = c[q] + (out[i * dims + q] - c[q]) * scale;
        }
    }
}

/// The membership-weighted mean squared distance from each new row to its nearest training rows; 0 without weight.
fn radii_from_neighbours(w: &[f64], dist: &[f64], m: usize, k: usize, out: &mut [f64]) {
    for i in 0..m {
        let mut acc = 0.0;
        let mut wsum = 0.0;
        for t in 0..k {
            let wt = w[i * k + t];
            acc += wt * dist[i * k + t] * dist[i * k + t];
            wsum += wt;
        }
        out[i] = if wsum > 0.0 { acc / wsum } else { 0.0 };
    }
}

/// The out-of-distribution check, from the data alone: each new row's membership-weighted mean squared distance to
/// its k nearest training rows, into `out` (m long). BadNeighbors for an empty side or k outside 1..=n.
pub fn local_radii_of_new(
    train_x: &[f64],
    n: usize,
    d: usize,
    new_x: &[f64],
    m: usize,
    k: usize,
    out: &mut [f64],
) -> Fallible<()> {
    let (_, dist, w) = new_rows(train_x, n, d, new_x, m, k)?;
    radii_from_neighbours(&w, &dist, m, k, out);
    Ok(())
}

/// The attraction coefficient along an edge: 0 at a distance of 0 or below.
pub fn attract_coeff(d2: f64, a: f64, b: f64) -> f64 {
    if d2 <= 0.0 {
        return 0.0;
    }
    (-2.0 * a * b * zmath::pow(d2, b - 1.0)) / (a * zmath::pow(d2, b) + 1.0)
}

/// The repulsion coefficient from a non-neighbour: 4 for coincident points.
pub fn repel_coeff(d2: f64, a: f64, b: f64, repulsion: f64) -> f64 {
    if d2 <= 0.0 {
        return 4.0;
    }
    (2.0 * repulsion * b) / ((0.001 + d2) * (a * zmath::pow(d2, b) + 1.0))
}

pub fn clip_grad(v: f64) -> f64 {
    clip(v)
}

/// Every gradient component clipped to +-4, NaN to 0.
fn clip(v: f64) -> f64 {
    if v > 4.0 {
        return 4.0;
    }
    if v < -4.0 {
        return -4.0;
    }
    if v.is_nan() {
        return 0.0;
    }
    v
}

// ---- the natives ------------------------------------------------------------------------------------------------------

/// The number 0, which the Zig bridge answers for a call that makes no fit (and the null handle 0).
fn zero() -> Reply {
    Reply::Value(Answer::Int(0))
}

/// p * q, refused past the machine's sizes, where the Zig bridge's product stops the host.
fn product(a: &Args, p: usize, q: usize, what: &str) -> Refused<usize> {
    p.checked_mul(q).ok_or_else(|| a.refuse(format!("{what} is {p} * {q}, past the largest size of this machine")))
}

/// Data the neighbours are found in: every value finite. The distances are ORDERED to find the neighbours, and among
/// NaN or infinite distances Zig's scan picks the first point, the point itself included.
fn finite_data(a: &Args, v: &[f64], k: usize) -> Refused<()> {
    match v.iter().position(|x| !x.is_finite()) {
        Some(i) => Err(a.refuse(format!(
            "argument {k}, item {}, is {}: the neighbours are found by ordering distances, and a value that is not \
             finite has no place in an order",
            i + 1,
            v[i]
        ))),
        None => Ok(()),
    }
}

/// min_dist and spread (as the bridge has set it): finite. With either not finite the Zig's curve fit fails and the
/// fallback curve (1.577, 0.895) is answered as though it were the fit.
fn curve_settings(a: &Args, opts: &Options, k_min_dist: usize, k_spread: usize) -> Refused<()> {
    if !opts.min_dist.is_finite() {
        return Err(a.refuse(format!("argument {k_min_dist} is {}, and min_dist must be a finite number", opts.min_dist)));
    }
    if !opts.spread.is_finite() {
        return Err(a.refuse(format!("argument {k_spread} is {}, and spread must be a finite number", opts.spread)));
    }
    Ok(())
}

/// Labels, one per point, as the i32 the Zig bridge makes of each (`@intFromFloat`): a whole number of 32 bits, -1
/// (or any negative) for unknown; a fraction, NaN, an infinity or a number past i32 is refused.
fn labels_of(a: &Args, raw: &[f64], k: usize) -> Refused<Vec<i32>> {
    let mut out = Vec::with_capacity(raw.len());
    for (i, &v) in raw.iter().enumerate() {
        match stz_seam::exact_i64(v).and_then(|l| i32::try_from(l).ok()) {
            Some(l) => out.push(l),
            None => {
                return Err(a.refuse(format!(
                    "argument {k}, item {}, is {v}: a label is a whole number of 32 bits, -1 for an unknown one",
                    i + 1
                )));
            }
        }
    }
    Ok(out)
}

/// The labels argument `k`: None for an empty list (the ordinary fit); 0 is answered (Some(None)) when it does not
/// hold one label per point, as the Zig bridge answers it.
fn labels_arg(a: &Args, vals: &[RppVal], k: usize, n: usize) -> Refused<Option<Option<Vec<i32>>>> {
    match lists::numbers(a, vals, k)? {
        None => Ok(Some(None)),
        Some(l) if l.len() != n => Ok(None),
        Some(l) => Ok(Some(Some(labels_of(a, &l, k)?))),
    }
}

/// The UMAP answer, one shape for the plain fit and the resident one: [dims, a, b, the embedding (n x dims)], then,
/// when density was asked for, [correlation, the n local radii, slope, intercept].
fn umap_answer(r: &Result) -> Reply {
    let mut v = Vec::with_capacity(3 + r.embedding.len() + r.local_radii.len() + 3);
    v.push(f64_of(r.dims));
    v.push(r.a);
    v.push(r.b);
    v.extend_from_slice(&r.embedding);
    if !r.local_radii.is_empty() {
        v.push(r.density_correlation);
        v.extend_from_slice(&r.local_radii);
        v.push(r.density_slope);
        v.push(r.density_intercept);
    }
    Reply::numbers(v)
}

/// The bridge's settings of a layout: spread 0 or below reads 1, epochs 0 reads 200, a negative density lambda reads
/// 0, a density fraction outside (0, 1] reads 0.3 (a NaN one passes, as in Zig, and the library reads it as 0).
#[allow(clippy::too_many_arguments)]
fn layout_options(
    n_neighbors: usize,
    dims: usize,
    min_dist: f64,
    spread: f64,
    epochs: usize,
    seed: u64,
    dens_lambda: f64,
    dens_frac: f64,
) -> Options {
    Options {
        n_neighbors,
        dims,
        min_dist,
        spread: if spread <= 0.0 { 1.0 } else { spread },
        epochs: if epochs == 0 { 200 } else { epochs },
        seed,
        density_lambda: if dens_lambda < 0.0 { 0.0 } else { dens_lambda },
        density_frac: if dens_frac <= 0.0 || dens_frac > 1.0 { 0.3 } else { dens_frac },
        ..Options::default()
    }
}

/// umap(list x, n, d, neighbours, dims, min dist, spread, epochs, seed u64, list labels (an empty list: none), target
/// weight, density lambda, density fraction) -> [dims, a, b, the embedding (n x dims)] and, when density was asked
/// for, [correlation, the n local radii, slope, intercept]; 0 when the data or the settings make no fit.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn umap(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineumap", args, argc, out, |a, vals| {
            a.expect(13)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let nb = a.usize(4)?;
            let dims = a.usize(5)?;
            let min_dist = a.f64(6)?;
            let spread = a.f64(7)?;
            let epochs = a.usize(8)?;
            let seed = a.u64(9)?;
            if n == 0 || d == 0 || x.len() != product(a, n, d, "n * d")? || dims == 0 {
                return Ok(zero());
            }
            // labels: an empty list means unsupervised; -1 means "unknown for this point"
            let Some(labels) = labels_arg(a, vals, 10, n)? else {
                return Ok(zero());
            };
            let target_weight = a.f64(11)?;
            let dens_lambda = a.f64(12)?;
            let dens_frac = a.f64(13)?;
            let mut opts = layout_options(nb, dims, min_dist, spread, epochs, seed, dens_lambda, dens_frac);
            // a NaN weight passes, as in Zig, and the library reads it as 0 (the ordinary fit)
            opts.target_weight = if target_weight < 0.0 { 0.5 } else { target_weight };
            finite_data(a, &x, 1)?;
            curve_settings(a, &opts, 6, 7)?;

            let Ok(graph) = build_graph(&x, n, d, labels.as_deref(), opts) else {
                return Ok(zero());
            };
            // the embedding of n points in dims: Zig's product stops the host past usize
            product(a, n, dims, "n * dims")?;
            match run_on_graph(&x, n, d, &graph, opts) {
                Ok(r) => Ok(umap_answer(&r)),
                Err(_) => Ok(zero()),
            }
        })
    }
}

/// umaptransform(list train x, n, d, list train y, dims, list new x, m, k, a, b, epochs, seed u64, density slope,
/// density intercept, density on: above 0) -> [the embedding of the new points (m x dims), their m local radii]; 0
/// when the shapes do not agree or the neighbours cannot be had.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn umap_transform(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineumaptransform", args, argc, out, |a, vals| {
            a.expect(15)?;
            let Some(tx) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let Some(ty) = lists::numbers(a, vals, 4)? else {
                return Ok(zero());
            };
            let dims = a.usize(5)?;
            let Some(nx) = lists::numbers(a, vals, 6)? else {
                return Ok(zero());
            };
            let m = a.usize(7)?;
            let k = a.usize(8)?;
            let ca = a.f64(9)?;
            let cb = a.f64(10)?;
            let epochs = a.usize(11)?;
            let seed = a.u64(12)?;
            if n == 0
                || d == 0
                || m == 0
                || dims == 0
                || tx.len() != product(a, n, d, "n * d")?
                || ty.len() != product(a, n, dims, "n * dims")?
                || nx.len() != product(a, m, d, "m * d")?
            {
                return Ok(zero());
            }
            let Ok(mut out_c) = filled(product(a, m, dims, "m * dims")?, 0.0f64) else {
                return Ok(zero());
            };
            // the fit's density line; absent (slope 0, flag 0) for an ordinary fit
            let dens_slope = a.f64(13)?;
            let dens_intercept = a.f64(14)?;
            let dens_on = a.f64(15)? > 0.0;
            let Ok(mut radii) = filled(m, 0.0f64) else {
                return Ok(zero());
            };
            finite_data(a, &tx, 1)?;
            finite_data(a, &nx, 6)?;
            // with a or b not finite every step clips to 0 and the answer is the starting average, not a transform
            if !ca.is_finite() || !cb.is_finite() {
                return Err(a.refuse(format!("arguments 9 and 10 are {ca} and {cb}: the curve's a and b must be finite")));
            }
            let placed = transform_with_density(
                &tx,
                &ty,
                n,
                d,
                dims,
                &nx,
                m,
                k,
                ca,
                cb,
                epochs,
                seed,
                &mut out_c,
                dens_slope,
                dens_intercept,
                dens_on,
                Some(&mut radii),
            );
            if placed.is_err() {
                return Ok(zero());
            }
            // the new rows' original-space radii, always
            Ok(Reply::numbers(out_c.into_iter().chain(radii)))
        })
    }
}

/// umapgraphbuild(list x, n, d, neighbours, list labels (an empty list: none), target weight) -> a graph's handle;
/// the null handle 0 when the data or the settings make no graph.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn umap_graph_build(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineumapgraphbuild", args, argc, out, |a, vals| {
            a.expect(6)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let nb = a.usize(4)?;
            if n == 0 || d == 0 || x.len() != product(a, n, d, "n * d")? {
                return Ok(zero());
            }
            let Some(labels) = labels_arg(a, vals, 5, n)? else {
                return Ok(zero());
            };
            let target_weight = a.f64(6)?;
            finite_data(a, &x, 1)?;
            let opts = Options {
                n_neighbors: nb,
                target_weight: if target_weight < 0.0 { 0.5 } else { target_weight },
                ..Options::default()
            };
            match resident_create(&x, n, d, labels.as_deref(), opts) {
                Ok(rg) => Ok(Reply::Value(stz_seam::store(UmapGraph(rg), a)?)),
                Err(_) => Ok(zero()),
            }
        })
    }
}

/// umapgraphfree(graph) -> 1, whatever it was given (the bridge releases the handle; the graph drops).
pub fn umap_graph_free(g: Option<UmapGraph>) -> Fallible<i32> {
    drop(g);
    Ok(1)
}

/// umapgraphinfo(graph) -> [n, d, k, edges]; 0 for the null handle.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn umap_graph_info(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineumapgraphinfo", args, argc, out, |a, _| {
            a.expect(1)?;
            let Some(g) = a.nullable::<UmapGraph>(1)? else {
                return Ok(zero());
            };
            let rg = &g.0;
            Ok(Reply::numbers([f64_of(rg.n), f64_of(rg.d), f64_of(rg.k), f64_of(rg.graph.edges.len())]))
        })
    }
}

/// umapgraphbuilds() -> how many graphs were built in this process.
pub fn umap_graph_builds() -> Fallible<u64> {
    Ok(G_GRAPH_BUILDS.load(Ordering::Relaxed))
}

/// umaprunongraph(graph, dims, min dist, spread, epochs, seed u64, density lambda, density fraction) -> the UMAP
/// answer of `umap`; 0 for the null handle, dims 0, or a layout that cannot be had.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn umap_run_on_graph(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineumaprunongraph", args, argc, out, |a, _| {
            a.expect(8)?;
            let Some(g) = a.nullable::<UmapGraph>(1)? else {
                return Ok(zero());
            };
            let rg = &g.0;
            let dims = a.usize(2)?;
            let min_dist = a.f64(3)?;
            let spread = a.f64(4)?;
            let epochs = a.usize(5)?;
            let seed = a.u64(6)?;
            let dens_lambda = a.f64(7)?;
            let dens_frac = a.f64(8)?;
            if dims == 0 {
                return Ok(zero());
            }
            let opts = layout_options(rg.k, dims, min_dist, spread, epochs, seed, dens_lambda, dens_frac);
            curve_settings(a, &opts, 3, 4)?;
            product(a, rg.n, dims, "n * dims")?;
            match run_resident(rg, opts) {
                Ok(r) => Ok(umap_answer(&r)),
                Err(_) => Ok(zero()),
            }
        })
    }
}

/// umapknn(list x, n, d, k, on device: not 0) -> the n * k neighbour indices (0-based), nearest first: the device's
/// scan past its gate's door when asked (0 when it refuses), else the CPU's exact scan; 0 for a shape that makes none.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn umap_knn(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineumapknn", args, argc, out, |a, vals| {
            a.expect(5)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let k = a.usize(4)?;
            let on_device = a.f64(5)? != 0.0;
            if n < 3 || d == 0 || k == 0 || k >= n || x.len() != product(a, n, d, "n * d")? {
                return Ok(zero());
            }
            finite_data(a, &x, 1)?;
            if u32::try_from(n).is_err() {
                return Err(a.refuse(format!("{n} points: a neighbour table indexes at most 4294967295")));
            }
            let nk = product(a, n, k, "n * k")?;
            let (Ok(mut idx), Ok(mut dist)) = (filled(nk, 0u32), filled(nk, 0.0f64)) else {
                return Ok(zero());
            };
            if on_device {
                if !umap_gpu::knn(&x, n, d, k, &mut idx, &mut dist, true) {
                    return Ok(zero());
                }
            } else {
                knn_exact(&x, n, d, k, &mut idx, &mut dist);
            }
            Ok(Reply::numbers(idx.iter().map(|&v| f64::from(v))))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(n_neighbors: usize, epochs: usize) -> Options {
        Options { n_neighbors, epochs, ..Options::default() }
    }

    /// Two fits equal to the bit, NaN included (a fit without density reports a NaN correlation).
    fn same(p: &Result, q: &Result) -> bool {
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
        bits(&p.embedding) == bits(&q.embedding)
            && bits(&p.local_radii) == bits(&q.local_radii)
            && bits(&[p.a, p.b, p.density_correlation, p.density_slope, p.density_intercept])
                == bits(&[q.a, q.b, q.density_correlation, q.density_slope, q.density_intercept])
            && (p.n, p.dims) == (q.n, q.dims)
    }

    /// three blobs of `per` points in d, centred at 0, 25 and 50 (umap.zig's `blobs`)
    fn blobs(per: usize, d: usize) -> Vec<f64> {
        let n = per * 3;
        let mut x = vec![0.0; n * d];
        let mut rng = Rng::init(11);
        let centers = [0.0, 25.0, 50.0];
        for c in 0..3 {
            for kk in 0..per {
                let i = c * per + kk;
                for j in 0..d {
                    x[i * d + j] = centers[c] + (rng.uniform() - 0.5);
                }
            }
        }
        x
    }

    /// two interleaved groups the data does not separate (umap.zig's `interleaved`)
    fn interleaved(per: usize, d: usize) -> (Vec<f64>, Vec<i32>) {
        let n = per * 2;
        let mut x = vec![0.0; n * d];
        let mut y = vec![0; n];
        let mut rng = Rng::init(19);
        for i in 0..n {
            for j in 0..d {
                x[i * d + j] = rng.uniform() * 10.0;
            }
            y[i] = i32::from(i % 2 == 1);
        }
        (x, y)
    }

    /// a tight cluster and one twenty times more spread (umap.zig's `twoDensities`)
    fn two_densities(per: usize, d: usize) -> Vec<f64> {
        let n = per * 2;
        let mut x = vec![0.0; n * d];
        let mut rng = Rng::init(7);
        for i in 0..per {
            for t in 0..d {
                x[i * d + t] = (rng.uniform() - 0.5) * 0.15;
            }
        }
        for i in per..n {
            for t in 0..d {
                x[i * d + t] = 20.0 + (rng.uniform() - 0.5) * 3.0;
            }
        }
        x
    }

    fn nearest(p: &[f64], emb: &[f64], n: usize) -> usize {
        let mut best = 0;
        let mut bestv = f64::INFINITY;
        for j in 0..n {
            let dd = sq_dist(p, &emb[j * 2..j * 2 + 2]);
            if dd < bestv {
                bestv = dd;
                best = j;
            }
        }
        best
    }

    /// The dense fuzzy union the sparse one replaced (umap.zig's `fuzzyUnionDense`), the reference of the test.
    fn fuzzy_union_dense(idx: &[u32], wd: &[f64], n: usize, k: usize, edges: &mut Vec<Edge>, wmax: &mut f64) {
        let mut w = vec![0.0; n * n];
        for i in 0..n {
            for s in 0..k {
                let j = ix(idx[i * k + s]);
                if j == i {
                    continue;
                }
                w[i * n + j] = wd[i * k + s];
            }
        }
        for i in 0..n {
            for j in i + 1..n {
                let a = w[i * n + j];
                let b = w[j * n + i];
                let u = a + b - a * b;
                if u > 1e-12 {
                    edges.push(Edge { i: u32_of(i), j: u32_of(j), w: u });
                    if u > *wmax {
                        *wmax = u;
                    }
                }
            }
        }
    }

    #[test]
    fn the_curve_fit_reproduces_the_target_shape_and_min_dist_orders_a() {
        let (a, b) = fit_ab(0.1, 1.0);
        assert!(a > 0.0 && b > 0.0);
        let mut worst: f64 = 0.0;
        for i in 0..200 {
            let x = 3.0 * f64_of(i) / 199.0;
            let want = if x <= 0.1 { 1.0 } else { zmath::exp(-(x - 0.1) / 1.0) };
            let got = 1.0 / (1.0 + a * zmath::pow(x, 2.0 * b));
            worst = worst.max((got - want).abs());
        }
        assert!(worst < 0.06, "worst {worst}");
        // a smaller min_dist packs points more tightly: a bigger a
        assert!(fit_ab(0.001, 1.0).0 > fit_ab(0.8, 1.0).0);
    }

    #[test]
    fn the_coefficients_and_the_clip_by_hand() {
        assert_eq!(attract_coeff(1.0, 1.0, 1.0), -1.0);
        assert_eq!(attract_coeff(0.0, 1.0, 1.0), 0.0);
        assert_eq!(repel_coeff(1.0, 1.0, 1.0, 1.0), 2.0 / (1.001 * 2.0));
        assert_eq!(repel_coeff(0.0, 1.0, 1.0, 1.0), 4.0);
        assert_eq!((clip_grad(9.0), clip_grad(-9.0), clip_grad(f64::NAN), clip_grad(0.5)), (4.0, -4.0, 0.0, 0.5));
        let mut r = Rng::init(0);
        assert_eq!(r.state, 0x9E37_79B9_7F4A_7C15);
        let mut s = 0x9E37_79B9_7F4A_7C15u64;
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        assert_eq!(r.next(), s);
        assert_eq!(f64_of_u64((1u64 << 53) - 1), 9_007_199_254_740_991.0);
    }

    #[test]
    fn the_union_and_the_labels_by_hand() {
        // 0 -> 1, 1 -> 0, 2 -> 1 at weights 1, 1, 0.5: the pair (0, 1) is 1 + 1 - 1 = 1, the pair (1, 2) is 0.5
        let mut edges = Vec::new();
        let mut wmax = 0.0;
        fuzzy_union_sparse(&[1, 0, 1], &[1.0, 1.0, 0.5], 3, 1, &mut edges, &mut wmax).unwrap();
        assert_eq!(edges, vec![Edge { i: 0, j: 1, w: 1.0 }, Edge { i: 1, j: 2, w: 0.5 }]);
        assert_eq!(wmax, 1.0);
        // labels 0, 1, unknown at weight 0.5: (0, 1) disagree, times e^-5; (1, 2) unknown, times e^-1; then every
        // point's strongest edge renormalised to 1
        apply_labels(&mut edges, &[0, 1, -1], 0.5, 3, &mut wmax);
        let m = 0.5 * zmath::exp(-1.0);
        assert_eq!(edges[0].w, zmath::exp(-5.0) / m);
        assert_eq!(edges[1].w, 1.0);
        assert_eq!(wmax, 1.0);
    }

    #[test]
    fn the_knn_really_are_the_nearest() {
        let x = [0.0, 0.0, 1.0, 0.0, 5.0, 0.0, 10.0, 0.0];
        let (n, d, k) = (4, 2, 2);
        let mut idx = vec![0u32; n * k];
        let mut dist = vec![0.0; n * k];
        knn(&x, n, d, k, &mut idx, &mut dist).unwrap();
        assert_eq!((idx[0], idx[1]), (1, 2));
        assert_eq!(idx, vec![1, 2, 0, 2, 1, 0, 2, 1]);
        assert_eq!(dist, vec![1.0, 5.0, 1.0, 4.0, 4.0, 5.0, 5.0, 9.0]);
    }

    #[test]
    fn the_local_metric_hits_its_target() {
        let (per, d, k) = (12, 4, 6);
        let n = per * 3;
        let x = blobs(per, d);
        let mut idx = vec![0u32; n * k];
        let mut dist = vec![0.0; n * k];
        knn(&x, n, d, k, &mut idx, &mut dist).unwrap();
        let mut rho = vec![0.0; n];
        let mut sigma = vec![0.0; n];
        local_metric(&dist, n, k, &mut rho, &mut sigma);
        let target = zmath::log2(f64_of(k));
        for i in 0..n {
            let mut s = 0.0;
            for &v in &dist[i * k..i * k + k] {
                let dd = v - rho[i];
                s += if dd > 0.0 { zmath::exp(-dd / sigma[i]) } else { 1.0 };
            }
            assert!((target - s).abs() < 1e-3);
            assert!(sigma[i] > 0.0);
        }
    }

    #[test]
    fn the_sparse_fuzzy_union_is_the_dense_one_bit_for_bit() {
        let (n, d, k) = (300, 5, 12);
        let mut rng = Rng::init(99);
        let x: Vec<f64> = (0..n * d).map(|_| rng.uniform() * 10.0).collect();
        let mut idx = vec![0u32; n * k];
        let mut dist = vec![0.0; n * k];
        knn_exact(&x, n, d, k, &mut idx, &mut dist);
        let mut rho = vec![0.0; n];
        let mut sigma = vec![0.0; n];
        local_metric(&dist, n, k, &mut rho, &mut sigma);
        let mut wd = vec![0.0; n * k];
        for i in 0..n {
            for s in 0..k {
                let dd = dist[i * k + s] - rho[i];
                wd[i * k + s] = if dd > 0.0 { zmath::exp(-dd / sigma[i]) } else { 1.0 };
            }
        }
        let (mut es, mut ed) = (Vec::new(), Vec::new());
        let (mut ws, mut wdn) = (0.0, 0.0);
        fuzzy_union_sparse(&idx, &wd, n, k, &mut es, &mut ws).unwrap();
        fuzzy_union_dense(&idx, &wd, n, k, &mut ed, &mut wdn);
        assert_eq!(es.len(), ed.len());
        assert!(es.len() >= n * k / 2 && es.len() <= n * k);
        for (a, b) in es.iter().zip(ed.iter()) {
            assert_eq!((a.i, a.j, a.w.to_bits()), (b.i, b.j, b.w.to_bits()));
        }
        assert_eq!(ws.to_bits(), wdn.to_bits());
    }

    #[test]
    fn the_threaded_scan_is_the_serial_one_bit_for_bit() {
        let (n, d, k) = (203, 5, 7);
        let mut seed: u64 = 31;
        let x: Vec<f64> = (0..n * d)
            .map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                f64_of_u64((seed >> 33) % 100) / 99.0
            })
            .collect();
        let (mut ia, mut da) = (vec![0u32; n * k], vec![0.0; n * k]);
        let (mut ib, mut db) = (vec![0u32; n * k], vec![0.0; n * k]);
        let mut cand = vec![0.0; n];
        for i in 0..n {
            knn_exact_row(&x, n, d, k, i, &mut cand, &mut ia[i * k..i * k + k], &mut da[i * k..i * k + k]);
        }
        // the bands, as the gate would cut them past it, on 2 and on 8 threads
        for nt in [2, 8] {
            knn_exact_bands(&x, n, d, k, nt, &mut ib, &mut db);
            assert_eq!(ia, ib);
            assert!(da.iter().zip(db.iter()).all(|(p, q)| p.to_bits() == q.to_bits()));
        }
        // and through the gate itself
        KNN_GATE.lock().unwrap_or_else(PoisonError::into_inner).override_usize(2);
        knn_exact(&x, n, d, k, &mut ib, &mut db);
        KNN_GATE.lock().unwrap_or_else(PoisonError::into_inner).reset();
        assert_eq!(ia, ib);
        assert!(da.iter().zip(db.iter()).all(|(p, q)| p.to_bits() == q.to_bits()));
    }

    #[test]
    fn impossible_neighbour_counts_are_refused() {
        let x = [0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0];
        assert_eq!(run(&x, 4, 2, opts(10, 200)), Err(String::from(BAD_NEIGHBORS)));
        assert_eq!(run(&x, 4, 2, opts(1, 200)), Err(String::from(BAD_NEIGHBORS)));
        assert_eq!(run(&x, 2, 2, opts(2, 200)), Err(String::from(TOO_FEW_POINTS)));
        // a BadNeighbors fit still counts a build, as Zig counts it; TooFewPoints does not
        let before = G_GRAPH_BUILDS.load(Ordering::Relaxed);
        let _ = run(&x, 4, 2, opts(10, 200));
        assert!(G_GRAPH_BUILDS.load(Ordering::Relaxed) > before);
    }

    #[test]
    fn well_separated_clusters_stay_separated_and_finite() {
        let (per, d) = (15, 5);
        let n = per * 3;
        let x = blobs(per, d);
        let r = run(&x, n, d, opts(5, 300)).unwrap();
        assert!(r.embedding.iter().all(|v| v.is_finite()));
        let (mut within, mut wn, mut between, mut bn) = (0.0, 0usize, 0.0, 0usize);
        for i in 0..n {
            for j in i + 1..n {
                let dd = sq_dist(&r.embedding[i * 2..i * 2 + 2], &r.embedding[j * 2..j * 2 + 2]).sqrt();
                if i / per == j / per {
                    within += dd;
                    wn += 1;
                } else {
                    between += dd;
                    bn += 1;
                }
            }
        }
        assert!(between / f64_of(bn) > (within / f64_of(wn)) * 2.0);
        assert!(r.local_radii.is_empty() && r.density_correlation.is_nan());
    }

    #[test]
    fn the_same_seed_gives_the_same_embedding() {
        let (per, d) = (8, 3);
        let n = per * 3;
        let x = blobs(per, d);
        let o = Options { seed: 3, ..opts(4, 60) };
        let a = run(&x, n, d, o).unwrap();
        let b = run(&x, n, d, o).unwrap();
        assert!(same(&a, &b));
        let c = run(&x, n, d, Options { seed: 9, ..o }).unwrap();
        assert_ne!(a.embedding, c.embedding);
    }

    #[test]
    fn transforming_the_training_data_lands_back_and_moves_no_map() {
        let (per, d) = (12, 5);
        let n = per * 3;
        let x = blobs(per, d);
        let r = run(&x, n, d, opts(5, 300)).unwrap();
        let before = r.embedding.clone();
        let mut out = vec![0.0; n * 2];
        transform(&x, &r.embedding, n, d, 2, &x, n, 5, r.a, r.b, 60, 42, &mut out).unwrap();
        let right = (0..n).filter(|&i| nearest(&out[i * 2..i * 2 + 2], &r.embedding, n) / per == i / per).count();
        assert!(right >= n - 2, "{right} of {n}");
        // deterministic, and the training layout untouched
        let mut again = vec![0.0; n * 2];
        transform(&x, &r.embedding, n, d, 2, &x, n, 5, r.a, r.b, 60, 42, &mut again).unwrap();
        assert_eq!(out, again);
        assert_eq!(before, r.embedding);
        // a new point squarely inside each blob lands in it
        let mut newx = [0.0; 15];
        for c in 0..3 {
            for j in 0..d {
                newx[c * d + j] = f64_of(c) * 25.0;
            }
        }
        let mut o3 = [0.0; 6];
        transform(&x, &r.embedding, n, d, 2, &newx, 3, 5, r.a, r.b, 60, 42, &mut o3).unwrap();
        for c in 0..3 {
            assert_eq!(nearest(&o3[c * 2..c * 2 + 2], &r.embedding, n) / per, c);
        }
        // zero epochs: the weighted-average start, already in the right blob
        let mut o0 = [0.0; 2];
        transform(&x, &r.embedding, n, d, 2, &newx[..5], 1, 4, r.a, r.b, 0, 1, &mut o0).unwrap();
        assert!(o0.iter().all(|v| v.is_finite()));
        assert_eq!(nearest(&o0, &r.embedding, n) / per, 0);
        // more neighbours than training points
        let mut o1 = [0.0; 2];
        assert_eq!(
            transform(&x[..6], &x[..6], 3, 2, 2, &[0.5, 0.5], 1, 9, 1.5, 0.9, 10, 1, &mut o1),
            Err(String::from(BAD_NEIGHBORS))
        );
    }

    #[test]
    fn target_weight_zero_is_exactly_unsupervised_and_supervised_runs_repeat() {
        let (per, d) = (15, 4);
        let n = per * 2;
        let (x, y) = interleaved(per, d);
        let plain = run(&x, n, d, opts(5, 120)).unwrap();
        let zero = run_supervised(&x, n, d, Some(&y[..]), Options { target_weight: 0.0, ..opts(5, 120) }).unwrap();
        assert_eq!(plain.embedding, zero.embedding);
        let a = run_supervised(&x, n, d, Some(&y[..]), Options { seed: 8, ..opts(4, 100) }).unwrap();
        let b = run_supervised(&x, n, d, Some(&y[..]), Options { seed: 8, ..opts(4, 100) }).unwrap();
        assert!(same(&a, &b));
        assert_ne!(a.embedding, run(&x, n, d, Options { seed: 8, ..opts(4, 100) }).unwrap().embedding);
    }

    #[test]
    fn a_resident_graph_serves_fits_as_the_plain_path_does() {
        let (per, d) = (10, 3);
        let n = per * 3;
        let x = blobs(per, d);
        let o = opts(4, 80);
        let rg = resident_create(&x, n, d, None, o).unwrap();
        assert_eq!((rg.n, rg.d, rg.k), (n, d, 4));
        let before = G_GRAPH_BUILDS.load(Ordering::Relaxed);
        // a fit on it is the plain fit, to the bit, and builds no graph of its own
        assert!(same(&run_resident(&rg, o).unwrap(), &run(&x, n, d, o).unwrap()));
        let tight = run_resident(&rg, Options { min_dist: 0.01, ..o }).unwrap();
        assert!(same(&tight, &run(&x, n, d, Options { min_dist: 0.01, ..o }).unwrap()));
        assert!(tight.a > run_resident(&rg, o).unwrap().a);
        // and with density on, the same again: the target is built from the resident graph
        let dens = Options { density_lambda: 5.0, ..o };
        assert!(same(&run_resident(&rg, dens).unwrap(), &run(&x, n, d, dens).unwrap()));
        assert!(G_GRAPH_BUILDS.load(Ordering::Relaxed) >= before + 2);
        resident_free(rg);
    }

    #[test]
    fn lambda_zero_is_exactly_the_ordinary_fit_and_the_radii_are_a_data_product() {
        let (per, d) = (15, 3);
        let n = per * 2;
        let x = two_densities(per, d);
        let plain = run(&x, n, d, opts(6, 150)).unwrap();
        let zero = run(&x, n, d, Options { density_lambda: 0.0, ..opts(6, 150) }).unwrap();
        assert_eq!(plain.embedding, zero.embedding);

        let r = run(&x, n, d, Options { density_lambda: 2.0, ..opts(6, 150) }).unwrap();
        assert_eq!(r.local_radii.len(), n);
        assert!(!r.density_correlation.is_nan());
        // every point of the tight cluster sits closer to its neighbours than every point of the diffuse one
        let tight_max = r.local_radii[..per].iter().fold(0.0f64, |m, &v| m.max(v));
        let diffuse_min = r.local_radii[per..].iter().fold(f64::INFINITY, |m, &v| m.min(v));
        assert!(tight_max < diffuse_min);
        // the new points' own radii need no embedding: a familiar row inside the training range, an outlier past it
        let newx = [0.07, 0.07, 0.07, 200.0, 200.0, 200.0];
        let mut radii = [0.0; 2];
        local_radii_of_new(&x, n, d, &newx, 2, 6, &mut radii).unwrap();
        let train_max = r.local_radii.iter().fold(0.0f64, |m, &v| m.max(v));
        assert!(radii[1] > radii[0] * 100.0 && radii[0] < train_max && radii[1] > train_max * 10.0);
        // and the transform reports the same radii, at zero epochs and with the density placement on
        let mut out = [0.0; 4];
        let mut tr = [0.0; 2];
        transform_with_density(
            &x,
            &r.embedding,
            n,
            d,
            2,
            &newx,
            2,
            6,
            r.a,
            r.b,
            0,
            42,
            &mut out,
            r.density_slope,
            r.density_intercept,
            true,
            Some(&mut tr),
        )
        .unwrap();
        assert_eq!(radii, tr);
        assert!(out.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn supervision_does_not_redefine_density() {
        let (per, d) = (15, 3);
        let n = per * 2;
        let x = two_densities(per, d);
        let lab: Vec<i32> = (0..n).map(|i| i32::from(i % 2 == 1)).collect();
        let o = Options { density_lambda: 30.0, ..opts(6, 100) };
        let plain = run(&x, n, d, o).unwrap();
        let sup = run_supervised(&x, n, d, Some(&lab[..]), o).unwrap();
        assert_eq!(plain.local_radii.len(), n);
        let bits = |v: &[f64]| v.iter().map(|x| x.to_bits()).collect::<Vec<u64>>();
        assert_eq!(bits(&plain.local_radii), bits(&sup.local_radii));
        assert_ne!(bits(&plain.embedding), bits(&sup.embedding));
        assert!(sup.embedding.iter().all(|v| v.is_finite()) && !sup.density_correlation.is_nan());
    }

    #[test]
    fn the_density_placement_reaches_past_eight_dimensions() {
        // Zig returns silently past 8 dims; here the 9-dimensional point is placed like the 2-dimensional one
        let train_y: Vec<f64> = (0..9 * 3).map(|i| f64_of(i % 9)).collect();
        let idx = [0u32, 1, 2];
        let w = [1.0, 1.0, 1.0];
        let dist = [1.0, 1.0, 1.0];
        let mut out = vec![5.0; 9];
        apply_density_radius(&train_y, &idx, &w, &dist, &mut out, 1, 3, 9, 0.0, zmath::log(2.0));
        // the neighbours coincide (S = 0), so ||y - c||^2 = e^ln2 = 2
        let c: Vec<f64> = (0..9).map(f64_of).collect();
        let r2: f64 = out.iter().zip(c.iter()).map(|(o, c)| (o - c) * (o - c)).sum();
        assert!((r2 - 2.0).abs() < 1e-12);
    }
}
