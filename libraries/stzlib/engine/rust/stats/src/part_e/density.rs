//! Density preservation for neighbour embeddings -- the densMAP / den-SNE term (Narayan, Berger and Cho, 2021): each
//! point's local radius R_i = sum_j p_ij d(x_i, x_j)^2 / sum_j p_ij, in the data and in the embedding, and the Pearson
//! correlation of their logs, which the layout is asked to raise. Ported from `engine/src/density.zig` at stzlib
//! 9f08c4dec (its production code, lines 1-639), function for function.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! One definition of local density, two traversals: UMAP's sparse edge list (`build_target`, `apply_gradient`,
//! `accumulate_gradient`, `correlation`, `calibrate`) and t-SNE's dense n-by-n joint distribution (the `_dense`
//! functions). The edge version of the gradient moves the layout itself (+gradient, maximising); the two accumulating
//! versions add the NEGATED gradient to a buffer the caller descends.
//!
//! The arithmetic is Zig's, in Zig's order, including where it reads a squared distance: `build_target`,
//! `mean_log_radius_dense` and the embedding radii sum it in index form, one term after another, while
//! `mean_log_radius` and `build_target_dense` ask `similarity::stz_sim_euclidean_sq`, whose eight lanes re-associate --
//! as density.zig does, so each answer is the Zig's to the bit.
//!
//! Mapped as the brief of part (e) maps every Zig file: `buildTarget` is `build_target`, the allocator arguments are
//! dropped, the slices a Zig struct owns are `Vec`s (freed when the value drops; `deinit` is kept, and does nothing, so
//! a line-for-line port of a caller compiles), and `Target.radii` answers a new `Vec`.
//!
//! The logarithm and the exponential are compiler_rt's, as density.zig's `@log` and `@exp` are, from `super::zmath`,
//! so a radius, a correlation or a calibration is the Zig's to the last bit.
//!
//! Differences from the Zig:
//! * an edge or a pair that indexes past the data or the workspace panics, which the seam turns into a refusal, where
//!   Zig ReleaseSafe stops the host; a dimension past the largest i32 (the `@intCast` before a call into similarity)
//!   panics the same way;
//! * a Workspace's buffers start at zero (Zig leaves them undefined; every function writes them before reading).

use super::similarity;
use super::zmath;
use crate::numeric::f64_of;

/// Below this a radius is treated as "everything coincident" rather than fed to the logarithm.
const MIN_RADIUS: f64 = 1e-12;

/// Below this a standard deviation means the radii carry no spread, so the correlation is undefined and there is
/// nothing to push towards.
const MIN_SPREAD: f64 = 1e-12;

/// An edge of the fuzzy graph, in the shape both callers already hold (umap.zig's Edge has the same three fields).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub i: u32,
    pub j: u32,
    pub w: f64,
}

/// The per-point quantities that stay fixed for the whole run.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    /// P_i = sum_j p_ij -- the denominator of the radius, needed again by the gradient
    pub total: Vec<f64>,
    /// log R_i in the original space, already mean-centered
    pub centered: Vec<f64>,
    /// the norm of `centered`; zero means the data has no density variation to preserve
    pub norm: f64,
}

impl Target {
    /// Kept for the line-for-line port: the buffers are freed when the Target drops.
    pub fn deinit(&mut self) {}

    /// The radii themselves (not their logs): exp(centered + mean_log), the quantity with a unit.
    pub fn radii(&self, mean_log: f64) -> Vec<f64> {
        self.centered.iter().map(|c| zmath::exp(c + mean_log)).collect()
    }
}

/// An edge end as an index.
fn ix(v: u32) -> usize {
    usize::try_from(v).unwrap_or(usize::MAX)
}

/// A dimension as the i32 a Zig `@intCast` makes of it before a call into similarity; past i32 it panics, as Zig stops.
fn dim_i32(d: usize) -> i32 {
    i32::try_from(d).unwrap_or_else(|_| panic!("a dimension past the largest i32"))
}

/// The end shared by both targets: each summed radius divided by its total membership (0 without one), its log
/// (floored at MIN_RADIUS), the mean of the logs removed. Answers the norm of what is left.
fn log_and_center(total: &[f64], centered: &mut [f64], n: usize) -> f64 {
    let mut mean = 0.0;
    for i in 0..n {
        let r = if total[i] > 0.0 { centered[i] / total[i] } else { 0.0 };
        centered[i] = zmath::log(r.max(MIN_RADIUS));
        mean += centered[i];
    }
    mean /= f64_of(n);
    let mut norm = 0.0;
    for c in centered.iter_mut() {
        *c -= mean;
        norm += *c * *c;
    }
    norm.sqrt()
}

/// Original-space radii from the graph and the data itself (`x` is n rows of d). The distances are recomputed from
/// `x`: the edge list is symmetrised, so an edge j->i exists whose distance was only ever stored under i's row.
pub fn build_target(edges: &[Edge], x: &[f64], n: usize, d: usize) -> Target {
    let mut total = vec![0.0; n];
    let mut centered = vec![0.0; n];
    for e in edges {
        let ii = ix(e.i);
        let jj = ix(e.j);
        let mut s = 0.0;
        for t in 0..d {
            let diff = x[ii * d + t] - x[jj * d + t];
            s += diff * diff;
        }
        // an edge contributes to BOTH its endpoints' radii -- p is symmetric
        centered[ii] += e.w * s;
        centered[jj] += e.w * s;
        total[ii] += e.w;
        total[jj] += e.w;
    }
    let norm = log_and_center(&total, &mut centered, n);
    Target { total, centered, norm }
}

/// The mean of the uncentered log radii, which `build_target` subtracts away.
pub fn mean_log_radius(edges: &[Edge], x: &[f64], n: usize, d: usize) -> f64 {
    let mut acc = vec![0.0; n];
    let mut tot = vec![0.0; n];
    for e in edges {
        let ii = ix(e.i);
        let jj = ix(e.j);
        let s = similarity::stz_sim_euclidean_sq(&x[ii * d..], &x[jj * d..], dim_i32(d));
        acc[ii] += e.w * s;
        acc[jj] += e.w * s;
        tot[ii] += e.w;
        tot[jj] += e.w;
    }
    let mut mean = 0.0;
    for i in 0..n {
        let r = if tot[i] > 0.0 { acc[i] / tot[i] } else { 0.0 };
        mean += zmath::log(r.max(MIN_RADIUS));
    }
    mean / f64_of(n)
}

/// Scratch buffers for the per-epoch reduction, allocated once and reused.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    /// embedding radius per point, then its centered log, then dCorr/du_i
    pub radius: Vec<f64>,
    pub grad: Vec<f64>,
    /// set when the radii carry no spread, so the correlation is undefined and the only correct push is none
    pub degenerate: bool,
}

impl Workspace {
    pub fn init(n: usize) -> Workspace {
        Workspace { radius: vec![0.0; n], grad: vec![0.0; n], degenerate: false }
    }

    /// Kept for the line-for-line port: the buffers are freed when the Workspace drops.
    pub fn deinit(&mut self) {}
}

/// The Pearson correlation between the original and the current embedding log-radii (`y` is n rows of dims).
pub fn correlation(target: &Target, ws: &mut Workspace, edges: &[Edge], y: &[f64], n: usize, dims: usize) -> f64 {
    compute_radii(ws, edges, y, n, dims, &target.total);
    let st_norm = center_logs(&mut ws.radius, n);
    if st_norm < MIN_SPREAD || target.norm < MIN_SPREAD {
        return 0.0;
    }
    let mut dot = 0.0;
    for i in 0..n {
        dot += ws.radius[i] * target.centered[i];
    }
    dot / (st_norm * target.norm)
}

/// Adds lambda * alpha * d(correlation)/dy to the embedding, in place, each per-coordinate move through `clip_fn`.
/// Maximising, so the step is along +gradient. Answers the correlation before the step.
#[allow(clippy::too_many_arguments)]
pub fn apply_gradient(
    target: &Target,
    ws: &mut Workspace,
    edges: &[Edge],
    y: &mut [f64],
    n: usize,
    dims: usize,
    lambda: f64,
    alpha: f64,
    clip_fn: fn(f64) -> f64,
) -> f64 {
    compute_radii(ws, edges, y, n, dims, &target.total);

    // keep the radii: the gradient needs 1/R_i, and center_logs overwrites in place
    for i in 0..n {
        ws.grad[i] = ws.radius[i].max(MIN_RADIUS);
    }

    let corr = point_coefficients(target, ws, n);
    if corr == 0.0 && target.norm < MIN_SPREAD {
        return 0.0;
    }
    if ws.degenerate {
        return 0.0;
    }

    // one pass over the edges: an edge's two endpoints move by the same vector in opposite directions
    for e in edges {
        let ii = ix(e.i);
        let jj = ix(e.j);
        let c = e.w * (ws.grad[ii] + ws.grad[jj]) * lambda * alpha;
        for t in 0..dims {
            let delta = clip_fn(c * (y[ii * dims + t] - y[jj * dims + t]));
            y[ii * dims + t] += delta;
            y[jj * dims + t] -= delta;
        }
    }
    corr
}

/// Accumulates lambda * d(-correlation)/dy into a gradient buffer `dy`, sparse edges -- parametric UMAP's form, whose
/// optimiser subtracts what it is given. Answers the correlation.
#[allow(clippy::too_many_arguments)]
pub fn accumulate_gradient(
    target: &Target,
    ws: &mut Workspace,
    edges: &[Edge],
    y: &[f64],
    dy: &mut [f64],
    n: usize,
    dims: usize,
    lambda: f64,
) -> f64 {
    compute_radii(ws, edges, y, n, dims, &target.total);
    for i in 0..n {
        ws.grad[i] = ws.radius[i].max(MIN_RADIUS);
    }

    let corr = point_coefficients(target, ws, n);
    if ws.degenerate {
        return 0.0;
    }

    for e in edges {
        let ii = ix(e.i);
        let jj = ix(e.j);
        let c = e.w * (ws.grad[ii] + ws.grad[jj]) * lambda;
        for t in 0..dims {
            let g = c * (y[ii * dims + t] - y[jj * dims + t]);
            dy[ii * dims + t] -= g;
            dy[jj * dims + t] += g;
        }
    }
    corr
}

// ---- the dense variant: the same density, t-SNE's n-by-n p_ij ----------------------------------------------------------

/// Original-space radii from a dense joint distribution `pmat` (n by n, its upper triangle read).
pub fn build_target_dense(pmat: &[f64], x: &[f64], n: usize, d: usize) -> Target {
    let mut total = vec![0.0; n];
    let mut centered = vec![0.0; n];
    for i in 0..n {
        for j in i + 1..n {
            let w = pmat[i * n + j];
            if w <= 0.0 {
                continue;
            }
            let s = similarity::stz_sim_euclidean_sq(&x[i * d..], &x[j * d..], dim_i32(d));
            centered[i] += w * s;
            centered[j] += w * s;
            total[i] += w;
            total[j] += w;
        }
    }
    let norm = log_and_center(&total, &mut centered, n);
    Target { total, centered, norm }
}

/// The mean uncentered log radius for the dense case -- see `mean_log_radius`.
pub fn mean_log_radius_dense(pmat: &[f64], x: &[f64], n: usize, d: usize) -> f64 {
    let mut acc = vec![0.0; n];
    let mut tot = vec![0.0; n];
    for i in 0..n {
        for j in i + 1..n {
            let w = pmat[i * n + j];
            if w <= 0.0 {
                continue;
            }
            let mut s = 0.0;
            for t in 0..d {
                let diff = x[i * d + t] - x[j * d + t];
                s += diff * diff;
            }
            acc[i] += w * s;
            acc[j] += w * s;
            tot[i] += w;
            tot[j] += w;
        }
    }
    let mut mean = 0.0;
    for i in 0..n {
        let r = if tot[i] > 0.0 { acc[i] / tot[i] } else { 0.0 };
        mean += zmath::log(r.max(MIN_RADIUS));
    }
    mean / f64_of(n)
}

/// The correlation for a dense p_ij, without touching the layout.
pub fn correlation_dense(target: &Target, ws: &mut Workspace, pmat: &[f64], y: &[f64], n: usize, dims: usize) -> f64 {
    compute_radii_dense(ws, pmat, y, n, dims, &target.total);
    let st_norm = center_logs(&mut ws.radius, n);
    if st_norm < MIN_SPREAD || target.norm < MIN_SPREAD {
        return 0.0;
    }
    let mut dot = 0.0;
    for i in 0..n {
        dot += ws.radius[i] * target.centered[i];
    }
    dot / (st_norm * target.norm)
}

/// Accumulates lambda * d(-correlation)/dy into `dy`, dense p_ij: NEGATED relative to `apply_gradient`, because t-SNE
/// subtracts its buffer. Answers the correlation.
#[allow(clippy::too_many_arguments)]
pub fn accumulate_gradient_dense(
    target: &Target,
    ws: &mut Workspace,
    pmat: &[f64],
    y: &[f64],
    dy: &mut [f64],
    n: usize,
    dims: usize,
    lambda: f64,
) -> f64 {
    compute_radii_dense(ws, pmat, y, n, dims, &target.total);
    for i in 0..n {
        ws.grad[i] = ws.radius[i].max(MIN_RADIUS);
    }

    let corr = point_coefficients(target, ws, n);
    if ws.degenerate {
        return 0.0;
    }

    for i in 0..n {
        for j in i + 1..n {
            let w = pmat[i * n + j];
            if w <= 0.0 {
                continue;
            }
            let c = w * (ws.grad[i] + ws.grad[j]) * lambda;
            for t in 0..dims {
                let g = c * (y[i * dims + t] - y[j * dims + t]);
                dy[i * dims + t] -= g;
                dy[j * dims + t] += g;
            }
        }
    }
    corr
}

// ---- calibration: the density contract carried to points the fit never saw --------------------------------------------

/// The least-squares line of log R_embedded on log R_original over the training points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Calibration {
    pub slope: f64,
    pub intercept: f64,
    /// false when the fit had no density spread to learn from
    pub usable: bool,
}

/// The line through the training points, sparse edges. `mean_log_orig` is `mean_log_radius` of the data.
pub fn calibrate(
    target: &Target,
    ws: &mut Workspace,
    edges: &[Edge],
    y: &[f64],
    n: usize,
    dims: usize,
    mean_log_orig: f64,
) -> Calibration {
    compute_radii(ws, edges, y, n, dims, &target.total);
    calibrate_from(target, ws, n, mean_log_orig)
}

/// The dense counterpart -- same line, t-SNE's p_ij.
pub fn calibrate_dense(
    target: &Target,
    ws: &mut Workspace,
    pmat: &[f64],
    y: &[f64],
    n: usize,
    dims: usize,
    mean_log_orig: f64,
) -> Calibration {
    compute_radii_dense(ws, pmat, y, n, dims, &target.total);
    calibrate_from(target, ws, n, mean_log_orig)
}

fn calibrate_from(target: &Target, ws: &Workspace, n: usize, mean_log_orig: f64) -> Calibration {
    let mut mean_emb = 0.0;
    for i in 0..n {
        mean_emb += zmath::log(ws.radius[i].max(MIN_RADIUS));
    }
    mean_emb /= f64_of(n);

    let mut num = 0.0;
    let mut den = 0.0;
    for i in 0..n {
        let xe = target.centered[i];
        let ye = zmath::log(ws.radius[i].max(MIN_RADIUS)) - mean_emb;
        num += xe * ye;
        den += xe * xe;
    }
    if den < MIN_SPREAD || target.norm < MIN_SPREAD {
        return Calibration { slope: 0.0, intercept: mean_emb, usable: false };
    }
    let slope = num / den;
    Calibration { slope, intercept: mean_emb - slope * mean_log_orig, usable: true }
}

// ---- internals -----------------------------------------------------------------------------------------------------------

/// THE SHARED CORE. Given the raw embedding radii in `ws.radius` and a copy of them (floored) in `ws.grad`, leaves
/// `ws.grad` holding each point's coefficient of dCorr/dy and answers the correlation; marks the workspace degenerate
/// (and answers 0) when either side has no spread.
fn point_coefficients(target: &Target, ws: &mut Workspace, n: usize) -> f64 {
    let st_norm = center_logs(&mut ws.radius, n);
    if st_norm < MIN_SPREAD || target.norm < MIN_SPREAD {
        ws.degenerate = true;
        return 0.0;
    }
    ws.degenerate = false;

    let mut dot = 0.0;
    for k in 0..n {
        dot += ws.radius[k] * target.centered[k];
    }
    let corr = dot / (st_norm * target.norm);

    for k in 0..n {
        let dcorr = target.centered[k] / (st_norm * target.norm) - corr * ws.radius[k] / (st_norm * st_norm);
        let pk = target.total[k];
        ws.grad[k] = if pk > 0.0 { 2.0 * dcorr / (pk * ws.grad[k]) } else { 0.0 };
    }
    corr
}

/// The embedding radii over a dense p_ij, into `ws.radius`.
fn compute_radii_dense(ws: &mut Workspace, pmat: &[f64], y: &[f64], n: usize, dims: usize, total: &[f64]) {
    for r in &mut ws.radius[..n] {
        *r = 0.0;
    }
    for i in 0..n {
        for j in i + 1..n {
            let w = pmat[i * n + j];
            if w <= 0.0 {
                continue;
            }
            let mut s = 0.0;
            for t in 0..dims {
                let diff = y[i * dims + t] - y[j * dims + t];
                s += diff * diff;
            }
            ws.radius[i] += w * s;
            ws.radius[j] += w * s;
        }
    }
    for i in 0..n {
        ws.radius[i] = if total[i] > 0.0 { ws.radius[i] / total[i] } else { 0.0 };
    }
}

/// The embedding radii over an edge list, into `ws.radius`.
fn compute_radii(ws: &mut Workspace, edges: &[Edge], y: &[f64], n: usize, dims: usize, total: &[f64]) {
    for r in &mut ws.radius[..n] {
        *r = 0.0;
    }
    for e in edges {
        let ii = ix(e.i);
        let jj = ix(e.j);
        let mut s = 0.0;
        for t in 0..dims {
            let diff = y[ii * dims + t] - y[jj * dims + t];
            s += diff * diff;
        }
        ws.radius[ii] += e.w * s;
        ws.radius[jj] += e.w * s;
    }
    for i in 0..n {
        ws.radius[i] = if total[i] > 0.0 { ws.radius[i] / total[i] } else { 0.0 };
    }
}

/// Log (floored at MIN_RADIUS), then center, the first n values in place. Answers the norm of the centered values.
fn center_logs(v: &mut [f64], n: usize) -> f64 {
    let mut mean = 0.0;
    for i in 0..n {
        v[i] = zmath::log(v[i].max(MIN_RADIUS));
        mean += v[i];
    }
    mean /= f64_of(n);
    let mut norm = 0.0;
    for i in 0..n {
        v[i] -= mean;
        norm += v[i] * v[i];
    }
    norm.sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_clip(v: f64) -> f64 {
        v
    }

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    fn e(i: u32, j: u32, w: f64) -> Edge {
        Edge { i, j, w }
    }

    /// two tight points and two spread-out ones, a path with equal weights
    fn tiny_graph() -> (Vec<Edge>, Vec<f64>) {
        (vec![e(0, 1, 1.0), e(1, 2, 1.0), e(2, 3, 1.0)], vec![0.0, 0.1, 5.0, 15.0])
    }

    #[test]
    fn the_local_radius_says_which_points_sit_in_a_sparse_region() {
        let (edges, x) = tiny_graph();
        let t = build_target(&edges, &x, 4, 1);
        assert!(t.centered[0] < t.centered[3]);
        for i in 1..4 {
            assert!(t.centered[0] < t.centered[i]);
        }
    }

    #[test]
    fn membership_weights_the_radius() {
        let x = [0.0, 1.0, 10.0];
        let strong = [e(0, 1, 0.01), e(0, 2, 1.0)];
        let weak = [e(0, 1, 1.0), e(0, 2, 0.01)];
        let ts = build_target(&strong, &x, 3, 1);
        let tw = build_target(&weak, &x, 3, 1);
        let ms = mean_log_radius(&strong, &x, 3, 1);
        let mw = mean_log_radius(&weak, &x, 3, 1);
        let rs = zmath::exp(ts.centered[0] + ms);
        let rw = zmath::exp(tw.centered[0] + mw);
        assert!(rs > rw * 10.0);
        // radii() puts the mean back
        assert!(close(ts.radii(ms)[0], rs, 1e-12));
    }

    #[test]
    fn correlation_is_1_when_the_embedding_has_the_right_densities() {
        let (edges, x) = tiny_graph();
        let t = build_target(&edges, &x, 4, 1);
        let mut ws = Workspace::init(4);
        assert!(close(correlation(&t, &mut ws, &edges, &x, 4, 1), 1.0, 1e-12));
    }

    #[test]
    fn densities_in_the_wrong_order_give_minus_0_60() {
        let (edges, x) = tiny_graph();
        let t = build_target(&edges, &x, 4, 1);
        let mut ws = Workspace::init(4);
        let c = correlation(&t, &mut ws, &edges, &[0.0, 10.0, 14.9, 15.0], 4, 1);
        assert!(c < -0.5 && c > -0.7);
    }

    #[test]
    fn minus_1_needs_negated_radii() {
        let edges = [e(0, 1, 1.0), e(2, 3, 1.0)];
        let t = build_target(&edges, &[0.0, 1.0, 0.0, 10.0], 4, 1);
        let mut ws = Workspace::init(4);
        let c = correlation(&t, &mut ws, &edges, &[0.0, 10.0, 0.0, 1.0], 4, 1);
        assert!(close(c, -1.0, 1e-12));
    }

    #[test]
    fn the_gradient_improves_the_correlation() {
        let (edges, x) = tiny_graph();
        let t = build_target(&edges, &x, 4, 1);
        let mut ws = Workspace::init(4);
        let mut y = [0.0, 10.0, 14.9, 15.0];
        let before = correlation(&t, &mut ws, &edges, &y, 4, 1);
        for _ in 0..200 {
            apply_gradient(&t, &mut ws, &edges, &mut y, 4, 1, 1.0, 0.05, no_clip);
        }
        let after = correlation(&t, &mut ws, &edges, &y, 4, 1);
        assert!(after > before);
        assert!(after > 0.5);
    }

    #[test]
    fn the_term_cannot_translate_the_embedding() {
        let (edges, x) = tiny_graph();
        let t = build_target(&edges, &x, 4, 1);
        let mut ws = Workspace::init(4);
        let mut y = [0.0, 10.0, 14.9, 15.0];
        let before: f64 = y.iter().sum();
        apply_gradient(&t, &mut ws, &edges, &mut y, 4, 1, 1.0, 0.05, no_clip);
        let after: f64 = y.iter().sum();
        assert!(close(before, after, 1e-9));
    }

    #[test]
    fn no_density_variation_means_no_gradient() {
        let edges = [e(0, 1, 1.0), e(1, 2, 1.0), e(2, 3, 1.0)];
        let t2 = build_target(&edges, &[2.0, 2.0, 2.0, 2.0], 4, 1);
        assert!(close(t2.norm, 0.0, 1e-12));
        let mut ws = Workspace::init(4);
        let mut y = [0.0, 1.0, 2.0, 3.0];
        let saved = y;
        let c = apply_gradient(&t2, &mut ws, &edges, &mut y, 4, 1, 1.0, 0.1, no_clip);
        assert_eq!(c, 0.0);
        assert_eq!(y, saved);
    }

    #[test]
    fn coincident_points_do_not_produce_a_nan_radius() {
        let t = build_target(&[e(0, 1, 1.0), e(1, 2, 1.0)], &[3.0, 3.0, 3.0], 3, 1);
        assert!(t.centered.iter().all(|c| !c.is_nan()));
        assert!(!t.norm.is_nan());
    }

    #[test]
    fn dense_and_sparse_agree_on_the_same_graph() {
        let n = 5;
        let x = [0.0, 0.3, 1.0, 5.0, 12.0];
        let edges = [e(0, 1, 0.4), e(1, 2, 0.25), e(2, 3, 0.2), e(3, 4, 0.15), e(0, 2, 0.05)];
        let mut pmat = vec![0.0; n * n];
        for ed in &edges {
            pmat[ix(ed.i) * n + ix(ed.j)] = ed.w;
            pmat[ix(ed.j) * n + ix(ed.i)] = ed.w;
        }
        let ts = build_target(&edges, &x, n, 1);
        let td = build_target_dense(&pmat, &x, n, 1);
        assert!(close(ts.norm, td.norm, 1e-12));
        for k in 0..n {
            assert!(close(ts.total[k], td.total[k], 1e-12));
            assert!(close(ts.centered[k], td.centered[k], 1e-12));
        }
        let mut ws = Workspace::init(n);
        let y = [0.0, 1.0, 1.5, 4.0, 9.0];
        let cs = correlation(&ts, &mut ws, &edges, &y, n, 1);
        let cd = correlation_dense(&td, &mut ws, &pmat, &y, n, 1);
        assert!(close(cs, cd, 1e-12));
        // and the two mean log radii, and the two calibrations
        assert!(close(mean_log_radius(&edges, &x, n, 1), mean_log_radius_dense(&pmat, &x, n, 1), 1e-12));
        let ms = mean_log_radius(&edges, &x, n, 1);
        let ks = calibrate(&ts, &mut ws, &edges, &y, n, 1, ms);
        let kd = calibrate_dense(&td, &mut ws, &pmat, &y, n, 1, ms);
        assert!(ks.usable && kd.usable);
        assert!(close(ks.slope, kd.slope, 1e-12));
        assert!(close(ks.intercept, kd.intercept, 1e-12));
    }

    #[test]
    fn the_dense_gradient_has_the_sign_a_descent_buffer_needs() {
        let n = 5;
        let x = [0.0, 0.3, 1.0, 5.0, 12.0];
        let mut pmat = vec![0.0; n * n];
        for (i, j, w) in [(0, 1, 0.4), (1, 2, 0.25), (2, 3, 0.2), (3, 4, 0.15)] {
            pmat[i * n + j] = w;
            pmat[j * n + i] = w;
        }
        let t = build_target_dense(&pmat, &x, n, 1);
        let mut ws = Workspace::init(n);
        let mut y = [0.0, 8.0, 11.0, 11.7, 12.0];
        let mut dy = vec![0.0; n];
        let before = correlation_dense(&t, &mut ws, &pmat, &y, n, 1);
        assert!(before < -0.9);
        for _ in 0..2000 {
            dy.iter_mut().for_each(|v| *v = 0.0);
            accumulate_gradient_dense(&t, &mut ws, &pmat, &y, &mut dy, n, 1, 1.0);
            for k in 0..n {
                y[k] -= 200.0 * dy[k];
            }
        }
        let after = correlation_dense(&t, &mut ws, &pmat, &y, n, 1);
        assert!(after > 0.99);
    }

    #[test]
    fn the_sparse_accumulating_gradient_is_the_dense_one_on_the_same_graph() {
        let n = 5;
        let x = [0.0, 0.3, 1.0, 5.0, 12.0];
        let edges = [e(0, 1, 0.4), e(1, 2, 0.25), e(2, 3, 0.2), e(3, 4, 0.15)];
        let mut pmat = vec![0.0; n * n];
        for ed in &edges {
            pmat[ix(ed.i) * n + ix(ed.j)] = ed.w;
            pmat[ix(ed.j) * n + ix(ed.i)] = ed.w;
        }
        let ts = build_target(&edges, &x, n, 1);
        let td = build_target_dense(&pmat, &x, n, 1);
        let y = [0.0, 8.0, 11.0, 11.7, 12.0];
        let mut ws = Workspace::init(n);
        let mut dys = vec![0.0; n];
        let mut dyd = vec![0.0; n];
        let cs = accumulate_gradient(&ts, &mut ws, &edges, &y, &mut dys, n, 1, 1.0);
        let cd = accumulate_gradient_dense(&td, &mut ws, &pmat, &y, &mut dyd, n, 1, 1.0);
        assert!(close(cs, cd, 1e-12));
        for k in 0..n {
            assert!(close(dys[k], dyd[k], 1e-12));
        }
    }

    #[test]
    fn a_dense_degenerate_case_pushes_nothing_rather_than_nan() {
        let n = 4;
        let mut pmat = vec![0.1; n * n];
        for i in 0..n {
            pmat[i * n + i] = 0.0;
        }
        let t = build_target_dense(&pmat, &[2.0, 2.0, 2.0, 2.0], n, 1);
        let mut ws = Workspace::init(n);
        let y = [0.0, 1.0, 2.0, 3.0];
        let mut dy = vec![0.0; n];
        let c = accumulate_gradient_dense(&t, &mut ws, &pmat, &y, &mut dy, n, 1, 1.0);
        assert_eq!(c, 0.0);
        assert!(dy.iter().all(|v| *v == 0.0));
        // and the calibration says it cannot be used
        let k = calibrate_dense(&t, &mut ws, &pmat, &y, n, 1, 0.0);
        assert!(!k.usable);
        assert_eq!(k.slope, 0.0);
    }
}
