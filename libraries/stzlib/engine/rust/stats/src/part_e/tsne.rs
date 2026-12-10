//! t-SNE, exact: `tsne.zig` at stzlib 9f08c4dec, before its first test (line 727) -- the seeded generator, the
//! perplexity calibration (the per-point bandwidth search), the joint distribution P, the KL gradient, the descent with
//! early exaggeration, momentum and adaptive gains, the density-preserving term (den-SNE, through `super::density`),
//! and the out-of-sample transform; with four natives of part (e) from `ring_bridge_stats.zig`: tsne, tsnejointp,
//! tsnetransform and localradiiofnew (the last calls umap.zig's `localRadiiOfNew`, here `super::umap::
//! local_radii_of_new`).
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! Function for function, in Zig's order of operations. Every `pub fn` of tsne.zig keeps its mapped name and signature
//! (ptsne.zig and pumap.zig call `jointP`, `klGradient`, `sqDist` and `run`): the allocator argument is dropped, an
//! error union whose only error is OutOfMemory answers its plain value, and `run` and `transform` answer
//! `Err(name)` with the name of the Zig error (`TooFewPoints`, `BadPerplexity`, `OutOfMemory`). `Result` is the Zig
//! struct of that name, answered by value (its `deinit` is Rust's drop).
//!
//! The device paths are tsne_gpu.zig's, called through `super::tsne_gpu` exactly where the Zig calls them: `buildP`
//! when the fit asks for two dimensions, `prepare`/`epoch`/`release` around the descent, `dropResidentP` when the fit
//! ends. Under their gate (500 points) they answer the CPU path without opening a device.
//!
//! `@exp`, `@log` and `@cos` are compiler_rt's in the Zig library (the shipped stz_stats.dll imports none of them from
//! the C runtime), and they come from `super::zmath`, the group's one port of them, not from Rust's std, which calls
//! the C runtime and may differ in the last bit. t-SNE's descent amplifies a last-bit difference into a different
//! picture; with these, a seeded fit is the Zig's to the last bit (the golden test below holds digests taken from the
//! Zig: the joint P, fits in two and three dimensions, seed 0, both transforms, and the trustworthiness of the
//! result). A den-SNE fit is the Zig's to the last bit with density.rs's logarithm and exponential, also zmath's
//! (measured: with them, all seven den-SNE figures of a seeded fit match the Zig's bits; with Rust's std `ln` and
//! `exp`, none do).
//!
//! Differences from the Zig, each a refusal where the Zig stops the host or answers what only looks like an answer:
//! * a list item that is not a number is refused (Zig reads it as 0);
//! * a value that is not finite in a data list (x, the training x and y, the new rows) is refused. An infinity makes
//!   every distance to its row infinite, so the row's neighbour distribution falls back to uniform and no other row
//!   sees it: the fit answers ordinary coordinates for a row it never placed. A NaN turns every row of P it touches
//!   into NaN, which the KL record skips (a NaN p_ij fails its `> 1e-12` test), so the record reads a perfect 0 beside
//!   an embedding of NaN;
//! * a perplexity that is NaN is refused (tsne, tsnetransform): every comparison of run()'s range check is false for
//!   NaN, so it passes, and the bandwidth search then halves blindly for 50 steps into a P that looks like one.
//!   tsnejointp has no range check, and refuses a NaN or a negative perplexity, whose logarithm is NaN, for the same
//!   reason; 0 and the infinities stay (their targets, minus and plus infinity, are the honest limits: one neighbour,
//!   every neighbour);
//! * an argument the bridge converts with @intFromFloat (n, d, dims, iterations, m, k, a seed) is a whole number of its
//!   type: a fraction, NaN, an infinity or a negative number is refused (Zig truncates, or stops the host);
//! * a size whose product passes a usize (n * dims, n * n, m * dims) is refused where Zig's multiplication stops the
//!   host; a product that is the length of no list (n * d against the list) answers 0, as any n * d not the list's
//!   length does (STATS-SPLIT-01's input rule, as part (c) reads it);
//! * an allocation the machine cannot make answers 0 as the Zig's OutOfMemory does (Rust's own would stop the host).

use super::density;
use super::tsne_gpu;
use super::umap;
use super::zmath::{cos, exp, log};
use crate::lists::{self, Reply};
use crate::numeric::{f64_of, index_of};
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal};

/// Rust's Result: this module's `Result` is tsne.zig's struct.
type StdResult<T, E> = std::result::Result<T, E>;

/// The names of tsne.zig's `Error` set, as the texts an `Err` of `run` and `transform` carries.
const TOO_FEW_POINTS: &str = "TooFewPoints";
const BAD_PERPLEXITY: &str = "BadPerplexity";
const OUT_OF_MEMORY: &str = "OutOfMemory";

/// tsne.zig's `Options`, with its defaults.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// roughly "how many neighbours should count"; 5..50 in the original paper, and the result is sensitive to it
    pub perplexity: f64,
    pub dims: usize,
    pub iterations: usize,
    pub learning_rate: f64,
    /// P is multiplied by this for the first `exaggeration_iters` steps
    pub exaggeration: f64,
    pub exaggeration_iters: usize,
    pub momentum_initial: f64,
    pub momentum_final: f64,
    pub momentum_switch: usize,
    pub seed: u64,
    /// density preservation (den-SNE); 0 leaves t-SNE exactly as it was
    pub density_lambda: f64,
    /// the final fraction of iterations during which the density term is active
    pub density_frac: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            perplexity: 30.0,
            dims: 2,
            iterations: 1000,
            learning_rate: 200.0,
            exaggeration: 12.0,
            exaggeration_iters: 250,
            momentum_initial: 0.5,
            momentum_final: 0.8,
            momentum_switch: 250,
            seed: 42,
            density_lambda: 0.0,
            density_frac: 0.3,
        }
    }
}

/// tsne.zig's `Result`: what a fit answers.
#[derive(Debug)]
pub struct Result {
    /// n * dims
    pub embedding: Vec<f64>,
    /// the KL divergence after each iteration
    pub kl: Vec<f64>,
    pub n: usize,
    pub dims: usize,
    /// the original-space local radius per point; empty unless density was asked for
    pub local_radii: Vec<f64>,
    /// the correlation of original and embedded log-radii at the end; NaN when the term was never switched on
    pub density_correlation: f64,
    /// the line relating original to embedded log-radius; zero slope when density was not used
    pub density_slope: f64,
    pub density_intercept: f64,
}

/// tsne.zig's `Rng`: xorshift64, seeded; seed 0 is replaced by the golden-ratio constant.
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

    fn uniform(&mut self) -> f64 {
        f64_of_u53(self.next() >> 11) / 9_007_199_254_740_992.0
    }

    /// Box-Muller, as the Zig writes it.
    fn gauss(&mut self) -> f64 {
        let u1v = self.uniform().max(1e-12);
        let u2v = self.uniform();
        (-2.0 * log(u1v)).sqrt() * cos(2.0 * std::f64::consts::PI * u2v)
    }
}

/// A u64 below 2^53 as the double that holds it exactly (Zig's @floatFromInt of `next() >> 11`).
fn f64_of_u53(v: u64) -> f64 {
    let hi = u32::try_from(v >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(v & 0xFFFF_FFFF).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// tsne.zig's `sqDist`: the squared euclidean distance, summed in order. ann.zig and umap.zig keep their own copies
/// (`ann`'s private one, `umap::sq_dist`), as the Zig does.
pub fn sq_dist(a: &[f64], b: &[f64]) -> f64 {
    let mut s = 0.0;
    for (x, y) in a.iter().zip(b) {
        let d = x - y;
        s += d * d;
    }
    s
}

/// Row i of the conditional probability matrix for a precision `beta`, and its Shannon entropy in nats.
fn row_entropy(d2: &[f64], beta: f64, i: usize, out: &mut [f64]) -> f64 {
    let mut sum = 0.0;
    for (j, dd) in d2.iter().enumerate() {
        if j == i {
            out[j] = 0.0;
            continue;
        }
        let v = exp(-dd * beta);
        out[j] = v;
        sum += v;
    }
    if sum <= 0.0 {
        // every neighbour underflowed: a uniform row rather than a division by zero
        let n = d2.len();
        let u = 1.0 / f64_of(n - 1);
        for (j, o) in out.iter_mut().enumerate().take(n) {
            *o = if j == i { 0.0 } else { u };
        }
        return log(f64_of(n - 1));
    }
    let mut h = 0.0;
    for j in 0..d2.len() {
        if j == i {
            continue;
        }
        out[j] /= sum;
        if out[j] > 1e-12 {
            h += -out[j] * log(out[j]);
        }
    }
    h
}

/// tsne.zig's `conditionalP`: per point, the binary search for the Gaussian precision whose neighbour distribution has
/// entropy log(perplexity); the rows land in `p_out` (n x n).
pub fn conditional_p(x: &[f64], n: usize, d: usize, perplexity: f64, p_out: &mut [f64]) {
    let target = log(perplexity);
    let mut d2 = vec![0.0; n];
    let mut row = vec![0.0; n];

    for i in 0..n {
        let xi = &x[i * d..i * d + d];
        for (j, v) in d2.iter_mut().enumerate() {
            *v = sq_dist(xi, &x[j * d..j * d + d]);
        }

        let mut beta = 1.0;
        let mut lo = 0.0;
        let mut hi = f64::INFINITY;
        let mut tries = 0;
        while tries < 50 {
            let h = row_entropy(&d2, beta, i, &mut row);
            let diff = h - target;
            if diff.abs() < 1e-5 {
                break;
            }
            if diff > 0.0 {
                // entropy too high -> distribution too broad -> increase precision
                lo = beta;
                beta = if hi.is_infinite() { beta * 2.0 } else { (beta + hi) / 2.0 };
            } else {
                hi = beta;
                beta = (beta + lo) / 2.0;
            }
            tries += 1;
        }
        p_out[i * n..i * n + n].copy_from_slice(&row);
    }
}

/// tsne.zig's `jointP`: the conditional matrix, symmetrised, P_ij = (P_j|i + P_i|j) / 2n, the diagonal 0.
pub fn joint_p(x: &[f64], n: usize, d: usize, perplexity: f64, p_out: &mut [f64]) {
    conditional_p(x, n, d, perplexity, p_out);
    for i in 0..n {
        for j in i + 1..n {
            let v = (p_out[i * n + j] + p_out[j * n + i]) / (2.0 * f64_of(n));
            p_out[i * n + j] = v;
            p_out[j * n + i] = v;
        }
        p_out[i * n + i] = 0.0;
    }
}

/// tsne.zig's `klGradient`: the Student-t affinities into `q_num`, the gradient of KL(P || Q) into `dy`, and the KL.
pub fn kl_gradient(
    p: &[f64],
    y: &[f64],
    n: usize,
    dims: usize,
    exaggeration: f64,
    q_num: &mut [f64],
    dy: &mut [f64],
) -> f64 {
    let mut qsum = 0.0;
    for i in 0..n {
        q_num[i * n + i] = 0.0;
        for j in i + 1..n {
            let v = 1.0 / (1.0 + sq_dist(&y[i * dims..i * dims + dims], &y[j * dims..j * dims + dims]));
            q_num[i * n + j] = v;
            q_num[j * n + i] = v;
            qsum += 2.0 * v;
        }
    }
    if qsum <= 0.0 {
        qsum = 1e-12;
    }

    dy.fill(0.0);
    let mut kl = 0.0;
    for i in 0..n {
        for j in 0..n {
            if i == j {
                continue;
            }
            let pij = p[i * n + j] * exaggeration;
            let qij = q_num[i * n + j] / qsum;
            if pij > 1e-12 && qij > 1e-12 {
                kl += pij * log(pij / qij);
            }
            let mult = (pij - qij) * q_num[i * n + j];
            for t in 0..dims {
                dy[i * dims + t] += 4.0 * mult * (y[i * dims + t] - y[j * dims + t]);
            }
        }
    }
    kl
}

/// `len` zeros, or OutOfMemory where Zig's allocator answers it (Rust's own allocation would stop the host).
fn zeros(len: usize) -> StdResult<Vec<f64>, String> {
    let mut v = Vec::new();
    v.try_reserve_exact(len).map_err(|_| String::from(OUT_OF_MEMORY))?;
    v.resize(len, 0.0);
    Ok(v)
}

/// A product of two sizes, refused where Zig's `*` stops the host.
fn product(a: usize, b: usize, what: &str) -> StdResult<usize, String> {
    a.checked_mul(b).ok_or_else(|| format!("{what} ({a} * {b}) is past the largest size of this machine"))
}

/// tsne.zig's `run`: the exact O(n^2) fit. `Err` carries `TooFewPoints` (n below 3), `BadPerplexity` (below 1 or
/// above n - 1), `OutOfMemory`, or the text of a size past this machine (where Zig stops the host).
pub fn run(x: &[f64], n: usize, d: usize, opts: Options) -> StdResult<Result, String> {
    if n < 3 {
        return Err(String::from(TOO_FEW_POINTS));
    }
    // the perplexity is an entropy target, and it cannot exceed what n-1 neighbours can carry
    if opts.perplexity < 1.0 || opts.perplexity > f64_of(n - 1) {
        return Err(String::from(BAD_PERPLEXITY));
    }

    let mut p = zeros(product(n, n, "the n * n matrix P")?)?;
    // GS6b: the joint P is built on the device when the corpus earned it, and on the CPU otherwise. The resident P is
    // dropped when the fit ends, whatever the way out (Zig's `defer tsne_gpu.dropResidentP()`).
    let p_on_device = opts.dims == 2 && tsne_gpu::build_p(x, n, d, opts.perplexity, &mut p, false);
    let fit = descend(x, n, d, &opts, &mut p, p_on_device);
    tsne_gpu::drop_resident_p();
    fit
}

/// The rest of `run`, after P was allocated: P on the CPU when the device did not build it, then the descent.
fn descend(
    x: &[f64],
    n: usize,
    d: usize,
    opts: &Options,
    p: &mut [f64],
    p_on_device: bool,
) -> StdResult<Result, String> {
    if !p_on_device {
        // conditionalP and the symmetrisation inline in the Zig's run(), which is jointP line for line
        joint_p(x, n, d, opts.perplexity, p);
    }
    let p: &[f64] = p;

    let dims = opts.dims;
    let nd = product(n, dims, "the n * dims embedding")?;
    let mut y = zeros(nd)?;
    let mut dy = zeros(nd)?;
    let mut vel = zeros(nd)?;
    let mut gains = zeros(nd)?;
    let mut q_num = zeros(n * n)?;

    let mut rng = Rng::init(opts.seed);
    for v in y.iter_mut() {
        *v = rng.gauss() * 1e-4;
    }
    gains.fill(1.0);

    let mut kl = zeros(opts.iterations)?;

    // DENSITY PRESERVATION (den-SNE), when asked for: built from the symmetrised P, never the exaggerated copy
    let want_density = opts.density_lambda > 0.0 && n >= 3;
    let mut dens: Option<(density::Target, density::Workspace)> = None;
    let mut dens_corr = f64::NAN;
    let mut dens_start = opts.iterations;
    if want_density {
        dens = Some((density::build_target_dense(p, x, n, d), density::Workspace::init(n)));
        // Zig's @min(@max(frac, 0), 1): a NaN fraction reads as 0, as @max answers its other operand
        let frac = opts.density_frac.max(0.0).min(1.0);
        let on_for = f64_of(opts.iterations) * frac;
        // on_for lies in 0..=iterations: whole after the truncation Zig's @intFromFloat makes
        dens_start = opts.iterations.saturating_sub(index_of(on_for.trunc()).unwrap_or(opts.iterations));
    }

    // GS6a: the two n^2 passes run on the device when the corpus earned it; a refusal at any epoch drops to the CPU
    // for the rest of the fit
    let mut gs = tsne_gpu::prepare(p, n, dims);

    for it in 0..opts.iterations {
        let exaggerating = it < opts.exaggeration_iters;
        let scale = if exaggerating { opts.exaggeration } else { 1.0 };

        let mut kl_now = 0.0;
        let mut served = false;
        let mut refused = false;
        if let Some(s) = gs.as_mut() {
            match tsne_gpu::epoch(s, &y, scale, &mut dy) {
                Some(k) => {
                    kl_now = k;
                    served = true;
                }
                None => {
                    tsne_gpu::release(s);
                    refused = true;
                }
            }
        }
        if refused {
            gs = None;
        }
        if !served {
            // Q with the Student-t kernel, the gradient and the KL: the Zig's inline block, which is klGradient line
            // for line (kl_now is 0 here, as klGradient's own sum starts)
            kl_now = kl_gradient(p, &y, n, dims, scale, &mut q_num, &mut dy);
        }
        kl[it] = kl_now;

        // the density contribution goes into dy, so it rides the momentum and the gains with everything else
        if let Some((target, ws)) = dens.as_mut()
            && it >= dens_start
        {
            dens_corr =
                density::accumulate_gradient_dense(target, ws, p, &y, &mut dy, n, dims, opts.density_lambda);
        }

        // ADAPTIVE GAINS (Jacobs) and momentum
        let mom = if it < opts.momentum_switch { opts.momentum_initial } else { opts.momentum_final };
        for k in 0..nd {
            let same = (dy[k] > 0.0) == (vel[k] > 0.0);
            gains[k] = if same { gains[k] * 0.8 } else { gains[k] + 0.2 };
            if gains[k] < 0.01 {
                gains[k] = 0.01;
            }
            vel[k] = mom * vel[k] - opts.learning_rate * gains[k] * dy[k];
            y[k] += vel[k];
        }

        // recenter, so the cloud does not drift
        for t in 0..dims {
            let mut mean = 0.0;
            for i in 0..n {
                mean += y[i * dims + t];
            }
            mean /= f64_of(n);
            for i in 0..n {
                y[i * dims + t] -= mean;
            }
        }
    }

    let mut radii_out = Vec::new();
    let mut calib = density::Calibration { slope: 0.0, intercept: 0.0, usable: false };
    if let Some((target, ws)) = dens.as_mut() {
        let mean_log = density::mean_log_radius_dense(p, x, n, d);
        radii_out = target.radii(mean_log);
        // measured on the embedding actually returned
        dens_corr = density::correlation_dense(target, ws, p, &y, n, dims);
        calib = density::calibrate_dense(target, ws, p, &y, n, dims, mean_log);
    }

    if let Some(s) = gs.as_mut() {
        tsne_gpu::release(s);
    }

    Ok(Result {
        embedding: y,
        kl,
        n,
        dims,
        local_radii: radii_out,
        density_correlation: dens_corr,
        density_slope: if calib.usable { calib.slope } else { 0.0 },
        density_intercept: calib.intercept,
    })
}

// ---- placing a point the fit never saw ----------------------------------------------------------------------------

/// The conditional neighbour distribution of ONE new point over the training set, by the same entropy search; no
/// self-exclusion (the new point is no member of the training set).
fn conditional_row(d2: &[f64], n: usize, perplexity: f64, out: &mut [f64]) {
    let target = log(perplexity);
    let mut lo = 0.0;
    let mut hi = f64::INFINITY;
    let mut beta = 1.0;
    for _ in 0..60 {
        let mut sum = 0.0;
        for j in 0..n {
            let v = exp(-d2[j] * beta);
            out[j] = v;
            sum += v;
        }
        if sum <= 0.0 {
            let u = 1.0 / f64_of(n);
            out[..n].fill(u);
            return;
        }
        let mut h = 0.0;
        for o in out.iter_mut().take(n) {
            *o /= sum;
            if *o > 1e-12 {
                h += -*o * log(*o);
            }
        }
        let diff = h - target;
        if diff.abs() < 1e-5 {
            return;
        }
        if diff > 0.0 {
            lo = beta;
            beta = if hi.is_infinite() { beta * 2.0 } else { (beta + hi) / 2.0 };
        } else {
            hi = beta;
            beta = (beta + lo) / 2.0;
        }
    }
}

/// tsne.zig's `transform`, a CONSTRUCTED extension: the training map frozen, each new row started at the p-weighted
/// centroid of its neighbours and moved by the same KL over its one position, then, when `dens_on`, placed at the
/// radius the fit's density line gives. `out` is m x dims; `new_radii`, when given, receives each new row's
/// original-space radius. `Err` carries `TooFewPoints` (n below 2, m 0, dims past 8) or `BadPerplexity` (below 1 or
/// above n).
#[allow(clippy::too_many_arguments)]
pub fn transform(
    train_x: &[f64],
    train_y: &[f64],
    n: usize,
    d: usize,
    dims: usize,
    new_x: &[f64],
    m: usize,
    perplexity: f64,
    iterations: usize,
    learning_rate: f64,
    out: &mut [f64],
    dens_slope: f64,
    dens_intercept: f64,
    dens_on: bool,
    new_radii: Option<&mut [f64]>,
) -> StdResult<(), String> {
    if n < 2 || m == 0 {
        return Err(String::from(TOO_FEW_POINTS));
    }
    if perplexity < 1.0 || perplexity > f64_of(n) {
        return Err(String::from(BAD_PERPLEXITY));
    }
    if dims > 8 {
        return Err(String::from(TOO_FEW_POINTS));
    }

    let mut d2 = zeros(n)?;
    let mut pr = zeros(n)?;
    let mut new_radii = new_radii;

    for i in 0..m {
        let xi = &new_x[i * d..i * d + d];
        for (j, v) in d2.iter_mut().enumerate() {
            *v = sq_dist(xi, &train_x[j * d..j * d + d]);
        }
        conditional_row(&d2, n, perplexity, &mut pr);

        // the point's own local radius, weighted by the distribution just found
        let mut r_orig = 0.0;
        let mut psum = 0.0;
        for j in 0..n {
            r_orig += pr[j] * d2[j];
            psum += pr[j];
        }
        if psum > 0.0 {
            r_orig /= psum;
        }
        if let Some(nr) = new_radii.as_deref_mut() {
            nr[i] = r_orig;
        }

        // START AT THE p-WEIGHTED CENTROID
        let mut c = [0.0f64; 8];
        for j in 0..n {
            for t in 0..dims {
                c[t] += pr[j] * train_y[j * dims + t];
            }
        }
        if psum > 0.0 {
            for ct in c.iter_mut().take(dims) {
                *ct /= psum;
            }
        }
        out[i * dims..i * dims + dims].copy_from_slice(&c[..dims]);

        // minimise the SAME KL over this one position, the map frozen; Q normalised over this point's own row
        for iter in 0..iterations {
            let mut z = 0.0;
            for j in 0..n {
                let mut dd = 0.0;
                for t in 0..dims {
                    let diff = out[i * dims + t] - train_y[j * dims + t];
                    dd += diff * diff;
                }
                z += 1.0 / (1.0 + dd);
            }
            if z <= 0.0 {
                z = 1e-12;
            }

            let mut grad = [0.0f64; 8];
            for j in 0..n {
                let mut dd = 0.0;
                for t in 0..dims {
                    let diff = out[i * dims + t] - train_y[j * dims + t];
                    dd += diff * diff;
                }
                let num = 1.0 / (1.0 + dd);
                let q = num / z;
                let mult = 4.0 * (pr[j] - q) * num;
                for t in 0..dims {
                    grad[t] += mult * (out[i * dims + t] - train_y[j * dims + t]);
                }
            }
            let alpha = learning_rate * (1.0 - f64_of(iter) / f64_of(iterations));
            for t in 0..dims {
                out[i * dims + t] -= alpha * clip_t(grad[t]);
            }
        }

        // the density contract, by the same closed form UMAP's transform uses
        if dens_on {
            let mut s_spread = 0.0;
            for j in 0..n {
                let mut dd = 0.0;
                for t in 0..dims {
                    let diff = train_y[j * dims + t] - c[t];
                    dd += diff * diff;
                }
                s_spread += pr[j] * dd;
            }
            if psum > 0.0 {
                s_spread /= psum;
            }

            let target = exp(dens_intercept + dens_slope * log(r_orig.max(1e-12)));
            let want_sq = target - s_spread;
            let mut cur = 0.0;
            for t in 0..dims {
                let diff = out[i * dims + t] - c[t];
                cur += diff * diff;
            }
            if want_sq <= 0.0 {
                out[i * dims..i * dims + dims].copy_from_slice(&c[..dims]);
            } else if cur <= 1e-18 {
                if dims == 0 {
                    // Zig indexes out[i * dims] past an empty row here, which stops the host
                    return Err(String::from("no dimension to place the point along (dims is 0)"));
                }
                out[i * dims] = c[0] + want_sq.sqrt();
                out[i * dims + 1..i * dims + dims].copy_from_slice(&c[1..dims]);
            } else {
                let scale = (want_sq / cur).sqrt();
                for t in 0..dims {
                    out[i * dims + t] = c[t] + (out[i * dims + t] - c[t]) * scale;
                }
            }
        }
    }
    Ok(())
}

/// The bound the fit's own steps use; Zig's @min(@max(v, -4), 4), whose @max answers -4 for a NaN gradient, as Rust's
/// `max` does.
fn clip_t(v: f64) -> f64 {
    v.max(-4.0).min(4.0)
}

// ---- the natives --------------------------------------------------------------------------------------------------

/// The answer a Zig bridge gives with `rn(p, 0)`: no result.
fn zero() -> Reply {
    Reply::Value(Answer::Int(0))
}

/// Whether a list of `len` items is `a` rows of `b`: a product past usize is no length any list has.
fn rows_of(len: usize, a: usize, b: usize) -> bool {
    a.checked_mul(b) == Some(len)
}

/// Refuses a value that is not finite in data list argument `k` (see the header for why).
fn finite_data(a: &Args, k: usize, v: &[f64]) -> StdResult<(), Refusal> {
    match v.iter().find(|x| !x.is_finite()) {
        Some(bad) => Err(a.refuse(format!("argument {k} holds {bad}, and a finite number is wanted"))),
        None => Ok(()),
    }
}

/// A size product the bridge computes with `*`, refused where Zig's multiplication stops the host.
fn size_product(a: &Args, x: usize, y: usize, what: &str) -> StdResult<usize, Refusal> {
    product(x, y, what).map_err(|e| a.refuse(e))
}

/// What a native answers for an `Err` of `run` or `transform`: 0 for the Zig's error set (the bridge's catch), a
/// refusal for a size past this machine (where the Zig stops the host).
fn failed(a: &Args, e: String) -> StdResult<Reply, Refusal> {
    if e == TOO_FEW_POINTS || e == BAD_PERPLEXITY || e == OUT_OF_MEMORY {
        Ok(zero())
    } else {
        Err(a.refuse(e))
    }
}

/// tsne(list x, n, d, perplexity, dims, iterations, seed u64, density lambda, density fraction) -> [dims, iterations,
/// kl (iterations), embedding (n * dims)], then, when density was asked for, [correlation, radii (n), slope,
/// intercept]; 0 for an empty or ragged list, a shape that does not hold, or a fit the Zig refuses (fewer than 3
/// points, a perplexity outside 1..n-1, no memory). Iterations 0 is 1000; a negative lambda is 0; a fraction outside
/// (0, 1] is 0.3.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tsne(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetsne", args, argc, out, |a, vals| {
            a.expect(9)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let perp = a.f64(4)?;
            let dims = a.usize(5)?;
            let iters = a.usize(6)?;
            let seed = a.u64(7)?;
            if n == 0 || d == 0 || !rows_of(x.len(), n, d) || dims == 0 {
                return Ok(zero());
            }
            finite_data(a, 1, &x)?;
            if perp.is_nan() {
                return Err(a.refuse(String::from("argument 4, the perplexity, is NaN")));
            }
            // DENSITY PRESERVATION (den-SNE). 0 leaves t-SNE untouched.
            let dens_lambda = a.f64(8)?;
            let dens_frac = a.f64(9)?;
            let opts = Options {
                perplexity: perp,
                dims,
                iterations: if iters == 0 { 1000 } else { iters },
                seed,
                density_lambda: if dens_lambda < 0.0 { 0.0 } else { dens_lambda },
                density_frac: if dens_frac <= 0.0 || dens_frac > 1.0 { 0.3 } else { dens_frac },
                ..Options::default()
            };
            let r = match run(&x, n, d, opts) {
                Ok(r) => r,
                Err(e) => return failed(a, e),
            };
            let mut v = Vec::with_capacity(2 + r.kl.len() + r.embedding.len() + r.local_radii.len() + 3);
            v.push(f64_of(r.dims));
            v.push(f64_of(r.kl.len()));
            v.extend_from_slice(&r.kl);
            v.extend_from_slice(&r.embedding);
            // APPENDED: its absence is the signal that density was never asked for
            if !r.local_radii.is_empty() {
                v.push(r.density_correlation);
                v.extend_from_slice(&r.local_radii);
                v.push(r.density_slope);
                v.push(r.density_intercept);
            }
            Ok(Reply::numbers(v))
        })
    }
}

/// tsnejointp(list x, n, d, perplexity) -> the joint P, flat n * n (the CPU's); 0 for an empty or ragged list, fewer
/// than 4 points, d 0, n * d not the list's length, or no memory.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tsne_joint_p(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetsnejointp", args, argc, out, |a, vals| {
            a.expect(4)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            if n < 4 || d == 0 || !rows_of(x.len(), n, d) {
                return Ok(zero());
            }
            finite_data(a, 1, &x)?;
            let nn = size_product(a, n, n, "the n * n matrix P")?;
            let Ok(mut pm) = zeros(nn) else {
                return Ok(zero());
            };
            let perp = a.f64(4)?;
            if perp.is_nan() || perp < 0.0 {
                return Err(a.refuse(format!(
                    "argument 4, the perplexity, is {perp}, whose logarithm (the entropy target) is NaN"
                )));
            }
            joint_p(&x, n, d, perp, &mut pm);
            Ok(Reply::numbers(pm))
        })
    }
}

/// tsnetransform(list train x, n, d, list train y, dims, list new x, m, perplexity, iterations, rate, density slope,
/// density intercept, density on: above 0) -> [embedding (m * dims), radii (m)]; 0 for an empty or ragged list, a
/// shape that does not hold, or a placement the Zig refuses (fewer than 2 training rows, dims past 8, a perplexity
/// outside 1..n, no memory).
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tsne_transform(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetsnetransform", args, argc, out, |a, vals| {
            a.expect(13)?;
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
            let perp = a.f64(8)?;
            let iters = a.usize(9)?;
            let lr = a.f64(10)?;
            let dens_slope = a.f64(11)?;
            let dens_intercept = a.f64(12)?;
            let dens_on = a.f64(13)? > 0.0;

            if n == 0
                || d == 0
                || m == 0
                || dims == 0
                || !rows_of(tx.len(), n, d)
                || !rows_of(ty.len(), n, dims)
                || !rows_of(nx.len(), m, d)
            {
                return Ok(zero());
            }
            finite_data(a, 1, &tx)?;
            finite_data(a, 4, &ty)?;
            finite_data(a, 6, &nx)?;
            if perp.is_nan() {
                return Err(a.refuse(String::from("argument 8, the perplexity, is NaN")));
            }

            let md = size_product(a, m, dims, "the m * dims placement")?;
            let Ok(mut out_c) = zeros(md) else {
                return Ok(zero());
            };
            let Ok(mut radii) = zeros(m) else {
                return Ok(zero());
            };
            let placed = transform(
                &tx,
                &ty,
                n,
                d,
                dims,
                &nx,
                m,
                perp,
                iters,
                lr,
                &mut out_c,
                dens_slope,
                dens_intercept,
                dens_on,
                Some(&mut radii),
            );
            if let Err(e) = placed {
                return failed(a, e);
            }
            out_c.extend_from_slice(&radii);
            Ok(Reply::numbers(out_c))
        })
    }
}

/// localradiiofnew(list train x, n, d, list new x, m, k) -> each new row's original-space local radius over its k
/// nearest training rows (umap.zig's `localRadiiOfNew`, here `super::umap::local_radii_of_new`); 0 for an empty or
/// ragged list, a shape that does not hold (k 0 or past n), or a call umap refuses.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn local_radii_of_new(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginelocalradiiofnew", args, argc, out, |a, vals| {
            a.expect(6)?;
            let Some(tx) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let Some(nx) = lists::numbers(a, vals, 4)? else {
                return Ok(zero());
            };
            let m = a.usize(5)?;
            let k = a.usize(6)?;
            if n == 0 || d == 0 || m == 0 || k == 0 || k > n || !rows_of(tx.len(), n, d) || !rows_of(nx.len(), m, d) {
                return Ok(zero());
            }
            // the k nearest are chosen by distance, an order: a NaN or an infinity has no place in it
            finite_data(a, 1, &tx)?;
            finite_data(a, 4, &nx)?;
            let Ok(mut radii) = zeros(m) else {
                return Ok(zero());
            };
            if umap::local_radii_of_new(&tx, n, d, &nx, m, k, &mut radii).is_err() {
                return Ok(zero());
            }
            Ok(Reply::numbers(radii))
        })
    }
}

// ---- tests ---------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// tsne.zig's test helper: three tight, well-separated blobs.
    fn blobs(per: usize, d: usize) -> Vec<f64> {
        let n = per * 3;
        let mut x = vec![0.0; n * d];
        let mut rng = Rng::init(7);
        let centers = [0.0, 20.0, 40.0];
        for (c, center) in centers.iter().enumerate() {
            for k in 0..per {
                let i = c * per + k;
                for j in 0..d {
                    x[i * d + j] = center + rng.gauss() * 0.5;
                }
            }
        }
        x
    }

    /// tsne.zig's test helper: two clusters differing twentyfold in spread.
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

    fn opts(perplexity: f64, iterations: usize) -> Options {
        Options { perplexity, iterations, ..Options::default() }
    }

    #[test]
    fn the_perplexity_search_hits_its_target() {
        let n = 40;
        let d = 3;
        let x = blobs(n / 3, d);
        let nn = (n / 3) * 3;
        let mut p = vec![0.0; nn * nn];
        let perp = 10.0;
        conditional_p(&x, nn, d, perp, &mut p);
        for i in 0..nn {
            let mut h = 0.0;
            for j in 0..nn {
                let v = p[i * nn + j];
                if v > 1e-12 {
                    h += -v * v.ln();
                }
            }
            // exp(entropy) IS the perplexity
            assert!((h.exp() - perp).abs() <= 1e-3 * perp, "row {i}: {}", h.exp());
        }
    }

    #[test]
    fn p_is_a_probability_distribution() {
        // tsne.zig's test, and the hand check: symmetric, non-negative, zero diagonal, sums to one
        let n = 30;
        let d = 4;
        let x = blobs(n / 3, d);
        let r = run(&x, n, d, opts(8.0, 5)).unwrap();
        assert_eq!(r.embedding.len(), n * 2);
        let mut p = vec![0.0; n * n];
        joint_p(&x, n, d, 8.0, &mut p);
        let mut total = 0.0;
        for i in 0..n {
            assert_eq!(p[i * n + i], 0.0);
            for j in 0..n {
                assert!(p[i * n + j] >= 0.0);
                assert_eq!(p[i * n + j], p[j * n + i]);
                total += p[i * n + j];
            }
        }
        assert!((total - 1.0).abs() < 1e-9, "{total}");
    }

    #[test]
    fn the_joint_p_of_a_tiny_set_by_hand() {
        // four points on a line, 0 1 2 3, perplexity 2: P sums to 1, is symmetric, and the two inner points (each with
        // two neighbours at distance 1) are joined more strongly to their neighbours than the ends are to each other
        let x = [0.0, 1.0, 2.0, 3.0];
        let mut p = [0.0; 16];
        joint_p(&x, 4, 1, 2.0, &mut p);
        let total: f64 = p.iter().sum();
        assert!((total - 1.0).abs() < 1e-12, "{total}");
        for i in 0..4 {
            for j in 0..4 {
                assert_eq!(p[i * 4 + j], p[j * 4 + i]);
            }
        }
        assert!(p[1] > p[3]);
        assert!(p[1 * 4 + 2] > p[3]);
        // mirror symmetry of the line: P(0,1) = P(2,3)
        assert!((p[1] - p[2 * 4 + 3]).abs() < 1e-15);
    }

    #[test]
    fn the_kl_divergence_goes_down() {
        let n = 45;
        let d = 5;
        let x = blobs(n / 3, d);
        let r = run(&x, n, d, opts(10.0, 400)).unwrap();
        assert!(r.kl[399] < r.kl[260]);
        assert!(r.kl[399] >= 0.0);
    }

    #[test]
    fn well_separated_clusters_stay_separated() {
        let per = 15;
        let n = per * 3;
        let d = 5;
        let x = blobs(per, d);
        let r = run(&x, n, d, opts(5.0, 600)).unwrap();
        let (mut within, mut within_n, mut between, mut between_n) = (0.0, 0.0, 0.0, 0.0);
        for i in 0..n {
            for j in i + 1..n {
                let dist = sq_dist(&r.embedding[i * 2..i * 2 + 2], &r.embedding[j * 2..j * 2 + 2]).sqrt();
                if i / per == j / per {
                    within += dist;
                    within_n += 1.0;
                } else {
                    between += dist;
                    between_n += 1.0;
                }
            }
        }
        assert!(between / between_n > within / within_n * 3.0);
    }

    #[test]
    fn the_same_seed_gives_the_same_embedding() {
        let n = 30;
        let d = 3;
        let x = blobs(n / 3, d);
        let o = Options { perplexity: 6.0, iterations: 100, seed: 1, ..Options::default() };
        let a = run(&x, n, d, o).unwrap();
        let b = run(&x, n, d, o).unwrap();
        assert_eq!(a.embedding, b.embedding);
        let c = run(&x, n, d, Options { seed: 2, ..o }).unwrap();
        assert_ne!(a.embedding, c.embedding);
    }

    #[test]
    fn an_unsatisfiable_perplexity_is_refused() {
        let x = [0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0];
        assert_eq!(run(&x, 5, 2, opts(30.0, 1000)).unwrap_err(), BAD_PERPLEXITY);
        assert_eq!(run(&x, 2, 2, opts(1.0, 1000)).unwrap_err(), TOO_FEW_POINTS);
    }

    #[test]
    fn three_dimensions_work_as_well_as_two() {
        let n = 24;
        let d = 4;
        let x = blobs(n / 3, d);
        let r = run(&x, n, d, Options { perplexity: 5.0, iterations: 100, dims: 3, ..Options::default() }).unwrap();
        assert_eq!(r.dims, 3);
        assert_eq!(r.embedding.len(), n * 3);
        assert!(r.embedding.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn lambda_zero_is_exactly_plain_tsne() {
        let per = 12;
        let n = per * 2;
        let d = 3;
        let x = two_densities(per, d);
        let plain = run(&x, n, d, opts(5.0, 300)).unwrap();
        let zero = run(&x, n, d, Options { density_lambda: 0.0, ..opts(5.0, 300) }).unwrap();
        assert_eq!(plain.embedding, zero.embedding);
        assert!(zero.local_radii.is_empty());
        assert!(zero.density_correlation.is_nan());
    }

    #[test]
    fn no_density_line_leaves_the_placement_untouched() {
        let per = 12;
        let n = per * 2;
        let d = 3;
        let x = two_densities(per, d);
        let r = run(&x, n, d, opts(5.0, 300)).unwrap();
        assert!(r.density_correlation.is_nan());
        assert_eq!(r.density_slope, 0.0);
        let newx = [0.05, 0.05, 0.05];
        let mut a = [0.0; 2];
        let mut b = [0.0; 2];
        transform(&x, &r.embedding, n, d, 2, &newx, 1, 5.0, 200, 100.0, &mut a, 0.0, 0.0, false, None).unwrap();
        transform(&x, &r.embedding, n, d, 2, &newx, 1, 5.0, 200, 100.0, &mut b, 0.0, 0.0, false, None).unwrap();
        assert_eq!(a, b);
        assert!(a.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn a_perplexity_the_training_set_cannot_carry_is_refused() {
        let per = 5;
        let n = per * 2;
        let d = 2;
        let x = two_densities(per, d);
        let r = run(&x, n, d, opts(3.0, 100)).unwrap();
        let newx = [0.05, 0.05];
        let mut out = [0.0; 2];
        let e = transform(&x, &r.embedding, n, d, 2, &newx, 1, 999.0, 100, 100.0, &mut out, 0.0, 0.0, false, None);
        assert_eq!(e.unwrap_err(), BAD_PERPLEXITY);
    }

    #[test]
    fn the_transform_measures_the_new_rows_radius() {
        // with a radius slot given, a row inside the tight knot measures a smaller radius than one in the diffuse cloud
        let per = 12;
        let n = per * 2;
        let d = 3;
        let x = two_densities(per, d);
        let r = run(&x, n, d, opts(5.0, 200)).unwrap();
        let newx = [0.0, 0.0, 0.0, 20.0, 20.0, 20.0];
        let mut out = [0.0; 4];
        let mut rad = [0.0; 2];
        transform(&x, &r.embedding, n, d, 2, &newx, 2, 5.0, 100, 100.0, &mut out, 0.0, 0.0, false, Some(&mut rad))
            .unwrap();
        assert!(rad[0] < rad[1]);
    }

    fn mean_spread(v: &[f64], lo: usize, hi: usize, dims: usize) -> f64 {
        let (mut s, mut c) = (0.0, 0.0);
        for i in lo..hi {
            for j in i + 1..hi {
                s += sq_dist(&v[i * dims..i * dims + dims], &v[j * dims..j * dims + dims]).sqrt();
                c += 1.0;
            }
        }
        if c > 0.0 { s / c } else { 0.0 }
    }

    /// Mean distance from a placed point to the embedded positions of its k nearest training rows.
    fn reach_of(train_x: &[f64], train_y: &[f64], n: usize, d: usize, pt: &[f64], pos: &[f64], k: usize) -> f64 {
        let mut ds: Vec<f64> = (0..n).map(|j| sq_dist(pt, &train_x[j * d..j * d + d])).collect();
        let mut acc = 0.0;
        for _ in 0..k {
            let mut best = 0;
            let mut bv = f64::INFINITY;
            for (j, v) in ds.iter().enumerate() {
                if *v < bv {
                    bv = *v;
                    best = j;
                }
            }
            acc += sq_dist(pos, &train_y[best * 2..best * 2 + 2]).sqrt();
            ds[best] = f64::INFINITY;
        }
        acc / f64_of(k)
    }

    fn dens_opts(lambda: f64, iterations: usize, seed: u64) -> Options {
        Options { perplexity: 10.0, iterations, seed, density_lambda: lambda, ..Options::default() }
    }

    #[test]
    fn plain_tsne_carries_no_density_signal() {
        // a lambda this small reports the correlation without moving anything. Two of the Zig test's three seeds, so a
        // debug build stays well under a second (measured in Zig: -0.186 at 42, +0.125 at 1234)
        let per = 25;
        let x = two_densities(per, 4);
        for sd in [42, 1234] {
            let r = run(&x, per * 2, 4, dens_opts(1e-300, 800, sd)).unwrap();
            assert!(r.density_correlation.abs() < 0.3, "seed {sd}: {}", r.density_correlation);
        }
    }

    #[test]
    fn den_sne_recovers_it_and_the_drawn_sizes_follow() {
        let per = 25;
        let n = per * 2;
        let x = two_densities(per, 4);
        let plain = run(&x, n, 4, dens_opts(1e-300, 800, 42)).unwrap();
        let dens = run(&x, n, 4, dens_opts(1.0, 800, 42)).unwrap();
        assert!(dens.density_correlation > 0.85);
        assert!(dens.density_correlation > plain.density_correlation + 0.6);
        let rp = mean_spread(&plain.embedding, per, n, 2) / mean_spread(&plain.embedding, 0, per, 2);
        let rd = mean_spread(&dens.embedding, per, n, 2) / mean_spread(&dens.embedding, 0, per, 2);
        assert!(rp < 1.2, "{rp}");
        assert!(rd > 1.4, "{rd}");
    }

    #[test]
    fn the_default_lambda_sits_below_the_unstable_band() {
        // two of the Zig test's three seeds, the two ends of its measured spread (0.957 at 42, 0.900 at 1234)
        let per = 25;
        let x = two_densities(per, 4);
        let (mut lo, mut hi) = (1.0f64, -1.0f64);
        for sd in [42, 1234] {
            let r = run(&x, per * 2, 4, dens_opts(1.0, 800, sd)).unwrap();
            lo = lo.min(r.density_correlation);
            hi = hi.max(r.density_correlation);
        }
        assert!(lo > 0.85, "{lo}");
        assert!(hi - lo < 0.15, "{lo} {hi}");
    }

    #[test]
    fn density_is_paid_for_in_kl() {
        let per = 25;
        let x = two_densities(per, 4);
        let plain = run(&x, per * 2, 4, opts(10.0, 800)).unwrap();
        let dens = run(&x, per * 2, 4, dens_opts(1.0, 800, 42)).unwrap();
        assert!(dens.kl[799] > plain.kl[799]);
        assert!(plain.kl[799] > 0.0);
    }

    #[test]
    fn the_local_radii_put_every_tight_row_below_every_diffuse_one() {
        let per = 25;
        let n = per * 2;
        let x = two_densities(per, 4);
        let r = run(&x, n, 4, dens_opts(1.0, 300, 42)).unwrap();
        assert_eq!(r.local_radii.len(), n);
        let tight_max = r.local_radii[..per].iter().fold(0.0f64, |m, v| m.max(*v));
        let diffuse_min = r.local_radii[per..].iter().fold(f64::INFINITY, |m, v| m.min(*v));
        assert!(tight_max < diffuse_min);
    }

    #[test]
    fn density_does_not_disturb_the_exaggeration_phase() {
        let per = 12;
        let x = two_densities(per, 3);
        // 400 iterations, phase 0.3: the term starts at 280, well past the exaggeration's 100th
        let o = Options { exaggeration_iters: 100, density_lambda: 1.0, ..opts(5.0, 400) };
        let r = run(&x, per * 2, 3, o).unwrap();
        assert!(r.embedding.iter().all(|v| v.is_finite()));
        assert!(!r.density_correlation.is_nan());
    }

    #[test]
    fn the_constructed_transform_lands_near_the_fit_and_not_on_it() {
        let per = 25;
        let n = per * 2;
        let d = 4;
        let x = two_densities(per, d);
        let r = run(&x, n, d, dens_opts(1.0, 800, 42)).unwrap();
        let mut back = vec![0.0; n * 2];
        transform(&x, &r.embedding, n, d, 2, &x, n, 10.0, 200, 100.0, &mut back, 0.0, 0.0, false, None).unwrap();
        let mut disp = 0.0;
        for i in 0..n {
            disp += sq_dist(&back[i * 2..i * 2 + 2], &r.embedding[i * 2..i * 2 + 2]).sqrt();
        }
        disp /= f64_of(n);
        let (mut pair, mut c) = (0.0, 0.0);
        for i in 0..n {
            for j in i + 1..n {
                pair += sq_dist(&r.embedding[i * 2..i * 2 + 2], &r.embedding[j * 2..j * 2 + 2]).sqrt();
                c += 1.0;
            }
        }
        assert!(disp / (pair / c) < 0.35);
        let mut self_ok = 0;
        for i in 0..n {
            let mut best = 0;
            let mut bv = f64::INFINITY;
            for j in 0..n {
                let dd = sq_dist(&back[i * 2..i * 2 + 2], &r.embedding[j * 2..j * 2 + 2]);
                if dd < bv {
                    bv = dd;
                    best = j;
                }
            }
            if best == i {
                self_ok += 1;
            }
        }
        assert!(self_ok * 2 >= n / 2);
    }

    #[test]
    fn the_density_contract_carries_across() {
        let per = 25;
        let n = per * 2;
        let d = 4;
        let x = two_densities(per, d);
        let r = run(&x, n, d, dens_opts(1.0, 800, 42)).unwrap();
        assert!(r.density_correlation > 0.8);
        assert!(r.density_slope > 0.0);
        let newx = [0.0, 0.0, 0.0, 0.0, 20.0, 20.0, 20.0, 20.0];
        let mut out = [0.0; 4];
        let mut rad = [0.0; 2];
        let (s, b) = (r.density_slope, r.density_intercept);
        transform(&x, &r.embedding, n, d, 2, &newx, 2, 10.0, 200, 100.0, &mut out, s, b, true, Some(&mut rad)).unwrap();
        let tight = reach_of(&x, &r.embedding, n, d, &newx[0..4], &out[0..2], 8);
        let loose = reach_of(&x, &r.embedding, n, d, &newx[4..8], &out[2..4], 8);
        assert!(tight < loose);
        assert!(rad[0] < rad[1]);
    }

    #[test]
    fn an_outlier_lands_at_the_centre_and_its_radius_says_so() {
        let per = 25;
        let n = per * 2;
        let d = 4;
        let x = two_densities(per, d);
        let r = run(&x, n, d, dens_opts(1.0, 800, 42)).unwrap();
        let newx = [200.0, 200.0, 200.0, 200.0];
        let mut out = [0.0; 2];
        let mut rad = [0.0; 1];
        transform(&x, &r.embedding, n, d, 2, &newx, 1, 10.0, 200, 100.0, &mut out, 0.0, 0.0, false, Some(&mut rad))
            .unwrap();
        let origin_dist = (out[0] * out[0] + out[1] * out[1]).sqrt();
        let mut typical = 0.0;
        for i in 0..n {
            typical += sq_dist(&r.embedding[i * 2..i * 2 + 2], &[0.0, 0.0]).sqrt();
        }
        typical /= f64_of(n);
        assert!(origin_dist < typical / 5.0);
        let train_max = r.local_radii.iter().fold(0.0f64, |m, v| m.max(*v));
        assert!(rad[0] > train_max * 1000.0);
    }

    /// FNV-1a over the bits of each double, as the Zig reference harness folds them.
    fn digest(v: &[f64]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for x in v {
            h = (h ^ x.to_bits()).wrapping_mul(0x0000_0100_0000_01b3);
        }
        h
    }

    #[test]
    fn a_seeded_fit_is_the_zigs_to_the_last_bit() {
        // GOLDEN, from tsne.zig and trustworthiness.zig at 9f08c4dec, verbatim, built by Zig 0.15.2 ReleaseSafe with
        // libc on x86_64-windows (the device and density modules stubbed, the CPU path): the same data, options and
        // seeds, folded into the same digests
        let n = 18;
        let d = 3;
        let mut x = vec![0.0; n * d];
        for i in 0..n {
            for j in 0..d {
                x[i * d + j] = f64_of((i * 37 + j * 11) % 17) * 0.25 + f64_of(i / 6) * 5.0;
            }
        }

        let mut p = vec![0.0; n * n];
        joint_p(&x, n, d, 5.0, &mut p);
        assert_eq!(digest(&p), 0x3b32_a2db_e706_10ab);

        let r = run(&x, n, d, opts(5.0, 120)).unwrap();
        assert_eq!(digest(&r.embedding), 0x9f2e_e995_56f6_5280);
        assert_eq!(r.embedding[0].to_bits(), 0x4029_c5af_0ac4_025b);
        assert_eq!(digest(&r.kl), 0xaf9f_cc3d_544f_2c90);

        let o3 = Options {
            perplexity: 4.0,
            iterations: 60,
            dims: 3,
            seed: 7,
            exaggeration_iters: 20,
            momentum_switch: 20,
            ..Options::default()
        };
        let r3 = run(&x, n, d, o3).unwrap();
        assert_eq!(digest(&r3.embedding), 0xaffd_b95b_139d_889f);
        assert_eq!(digest(&r3.kl), 0x50cd_0258_e485_1ae2);

        let r0 = run(&x, n, d, Options { seed: 0, ..opts(3.0, 30) }).unwrap();
        assert_eq!(digest(&r0.embedding), 0x2ec0_8067_d3cd_eb20);

        let newx = [1.0, 2.0, 0.5, 11.0, 12.5, 10.0];
        let mut out = [0.0; 4];
        let mut rad = [0.0; 2];
        transform(&x, &r.embedding, n, d, 2, &newx, 2, 5.0, 50, 100.0, &mut out, 0.3, -0.2, true, Some(&mut rad))
            .unwrap();
        assert_eq!(digest(&out), 0xc3db_d72b_7991_29fd);
        assert_eq!(digest(&rad), 0x1dfa_707d_8e0a_6ebd);
        let mut out2 = [0.0; 4];
        transform(&x, &r.embedding, n, d, 2, &newx, 2, 5.0, 50, 100.0, &mut out2, 0.0, 0.0, false, None).unwrap();
        assert_eq!(digest(&out2), 0x3478_3e55_6f1c_e10b);

        let t = super::super::trustworthiness::cpu(&x, n, d, &r.embedding, 2, 4).unwrap();
        assert_eq!(t.to_bits(), 0x3fea_d23d_d5f3_a202);
    }

    #[test]
    fn clip_follows_zigs_nan_rule() {
        assert_eq!(clip_t(f64::NAN), -4.0);
        assert_eq!(clip_t(9.0), 4.0);
        assert_eq!(clip_t(-9.0), -4.0);
        assert_eq!(clip_t(0.5), 0.5);
    }
}
