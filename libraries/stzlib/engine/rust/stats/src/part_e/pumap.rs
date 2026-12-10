//! PARAMETRIC UMAP (Sainburg, McInnes and Gentner 2021): UMAP's fuzzy graph and its attraction and repulsion,
//! pushed back into the weights of a network instead of into free coordinates, so the layout is a function and its
//! transform is exact. Ported from `pumap.zig` at stzlib 9f08c4dec (the file before its tests, line 502), with its
//! bridge function of ring_bridge_stats.zig, ring_Pumap, as the native `pumap`. The transform is ptsne's, unchanged
//! (`ptsne::transform`, the native `ptsne_transform`): a forward pass does not care which objective trained it.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! The graph, the a/b curve and the two coefficients come from `umap`, the forward and backward passes from `nn`, the
//! density term from `density`; the network is built, flattened, folded and shaped by ptsne's shared section.
//!
//! Differences from the Zig:
//! * the layers own their weights (see ptsne.rs); the flat list answered is the same numbers in the same order;
//! * the density edges are copied from umap's edge list into density's Edge (the same three fields), where Zig casts
//!   one slice into the other;
//! * an allocation the caller sizes that cannot be made answers OutOfMemory (the bridge then answers 0), rather than
//!   stopping the host;
//! * the native, under the input rule: list items not numbers refused; the hidden widths and the labels read as whole
//!   numbers of usize and i32 (Zig truncates a fraction, stops the host past the type, or on NaN); the labels a list
//!   (empty for none, as the Ring face passes them), refused when they are no list (Zig reads that as no labels); x
//!   refused when it holds a value that is not finite, because the graph SORTS distances (and inf - inf is NaN); a
//!   network whose size passes a usize refused (Zig stops the host). That refusal is made before the graph is built,
//!   after the checks of the graph Zig answers 0 for first (fewer than 3 points, dims outside 1..8, a neighbour count
//!   outside 2..n-1): only a graph that fails later (no edge, the curve fit) with such a network is refused where Zig
//!   answers 0.

use super::ptsne::{
    Rng, filled, flat_weights, fold_input, item_i32, item_usize, net_size, product, rows_too_large, shape_of, too_large,
    xavier_net, zero, zeros,
};
use super::{density, nn, umap};
use crate::lists::{self, Reply};
use crate::numeric::f64_of;
use std::ffi::c_int;
use stz_seam::RppVal;

pub use super::decoder::{self, Decoder, train_decoder};

/// The options of a fit, with Zig's defaults.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub n_neighbors: usize,
    pub dims: usize,
    pub min_dist: f64,
    pub spread: f64,
    pub epochs: usize,
    /// the NETWORK's step size; its decay is applied to this, not to the gradient
    pub learning_rate: f64,
    pub repulsion: f64,
    pub negative_samples: usize,
    pub seed: u64,
    /// how far to trust supplied labels -- see umap.applyLabels
    pub target_weight: f64,
    /// density preservation (parametric densMAP)
    pub density_lambda: f64,
    pub density_frac: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            n_neighbors: 15,
            dims: 2,
            min_dist: 0.1,
            spread: 1.0,
            epochs: 400,
            learning_rate: 0.01,
            repulsion: 1.0,
            negative_samples: 5,
            seed: 42,
            target_weight: 0.5,
            density_lambda: 0.0,
            density_frac: 0.3,
        }
    }
}

/// A fit: the embedding f(X), the trained network in ptsne's encoding, the fitted curve.
#[derive(Clone, Debug)]
pub struct Result {
    /// n * dims -- f(X) for the training data
    pub embedding: Vec<f64>,
    /// the trained network, flattened, and its shape -- ptsne's encoding
    pub weights: Vec<f64>,
    pub shape: Vec<f64>,
    /// the fitted curve parameters
    pub a: f64,
    pub b: f64,
    pub n: usize,
    pub dims: usize,
    pub local_radii: Vec<f64>,
    pub density_correlation: f64,
}

/// An edge endpoint as an index (a u32 widened; usize has 32 bits at least on every target this crate builds for).
fn ix(v: u32) -> usize {
    v as usize
}

/// Fit the network. `labels` is one integer per point (-1 unknown) or None. Errors as Zig names them: TooFewPoints,
/// BadShape, OutOfMemory, and the graph's (umap::build_graph's) as it answers them.
pub fn run(
    x: &[f64],
    n: usize,
    d: usize,
    hidden: &[usize],
    labels: Option<&[i32]>,
    opts: Options,
) -> std::result::Result<Result, String> {
    if n < 3 {
        return Err(String::from("TooFewPoints"));
    }
    if hidden.is_empty() {
        return Err(String::from("BadShape"));
    }
    let dims = opts.dims;
    if dims == 0 || dims > 8 {
        return Err(String::from("BadShape"));
    }

    // ── THE GRAPH, from umap, supervision included ──
    let graph = umap::build_graph(
        x,
        n,
        d,
        labels,
        umap::Options {
            n_neighbors: opts.n_neighbors,
            dims,
            min_dist: opts.min_dist,
            spread: opts.spread,
            target_weight: opts.target_weight,
            ..umap::Options::default()
        },
    )?;

    // THE SAME NETWORK CONVENTION AS ptsne -- tanh hidden layers, a linear output, Xavier initialisation
    let mut rng = Rng::init(opts.seed);
    let mut net = xavier_net(d, hidden, dims, &mut || rng.uniform())?;

    // ── THE NETWORK'S INPUT IS STANDARDISED; the graph was built from the data as given ──
    let mut mean = zeros(d)?;
    let mut sdev = zeros(d)?;
    let mut xs = zeros(product(n, d, "the data's size")?)?;
    for t in 0..d {
        let mut m = 0.0;
        for i in 0..n {
            m += x[i * d + t];
        }
        m /= f64_of(n);
        let mut v = 0.0;
        for i in 0..n {
            let q = x[i * d + t] - m;
            v += q * q;
        }
        // a constant feature has no scale to divide by
        let sd = (v / f64_of(n)).sqrt();
        mean[t] = m;
        sdev[t] = if sd > 1e-12 { sd } else { 1.0 };
        for i in 0..n {
            xs[i * d + t] = (x[i * d + t] - m) / sdev[t];
        }
    }

    let ndims = product(n, dims, "the embedding's size")?;
    let mut y = zeros(ndims)?;
    let mut dy = zeros(ndims)?;
    // how many edges touched each point this epoch
    let mut visits = filled(n, 0usize)?;

    let mut ws = nn::Workspace::init(&net);

    // the SAME edge schedule the free-form optimiser uses
    let ne = graph.edges.len();
    let mut eps = zeros(ne)?;
    let mut next_sample = zeros(ne)?;
    for (i, e) in graph.edges.iter().enumerate() {
        eps[i] = graph.wmax / e.w;
        next_sample[i] = eps[i];
    }

    // ── density preservation, when asked for ──
    let want_density = opts.density_lambda > 0.0 && n >= 3;
    let mut dens: Option<(density::Target, density::Workspace)> = None;
    let mut dens_corr = f64::NAN;
    let mut dens_start = opts.epochs;
    // the PRE-SUPERVISION weights, so that turning labels on cannot redefine what density means
    let mut dens_buf: Vec<umap::Edge> = graph.edges.iter().map(|e| umap::Edge { i: e.i, j: e.j, w: e.w }).collect();
    let de: Vec<density::Edge> =
        graph.density_edges(&mut dens_buf).iter().map(|e| density::Edge { i: e.i, j: e.j, w: e.w }).collect();
    if want_density {
        let target = density::build_target(&de, x, n, d);
        let dws = density::Workspace::init(n);
        // Zig's @min(@max(frac, 0), 1): a NaN fraction reads as 0, as f64::max reads it
        let frac = opts.density_frac.max(0.0).min(1.0);
        let on_for = f64_of(opts.epochs) * frac;
        // on_for is in [0, epochs]: its truncation is a usize
        dens_start = opts.epochs.saturating_sub(crate::numeric::index_of(on_for.trunc()).unwrap_or(usize::MAX));
        dens = Some((target, dws));
    }

    // dims is at most 8 (checked above), so Zig's fixed buffer holds every row
    let mut scratch = [0.0f64; 64];

    for epoch in 0..opts.epochs {
        // forward everything, with the weights fixed for the whole pass
        for i in 0..n {
            nn::forward_into(&net, &mut ws, &xs[i * d..i * d + d], &mut y[i * dims..i * dims + dims]);
        }

        dy.fill(0.0);
        visits.fill(0);

        // ── THE SIGN: backward_from_delta SUBTRACTS what it is given, so the buffer holds -g ──
        let next_epoch = f64_of(epoch + 1);
        for (ei, e) in graph.edges.iter().enumerate() {
            if next_sample[ei] > next_epoch {
                continue;
            }
            next_sample[ei] += eps[ei];

            let ii = ix(e.i);
            let jj = ix(e.j);
            let yi = &y[ii * dims..ii * dims + dims];
            let yj = &y[jj * dims..jj * dims + dims];

            visits[ii] += 1;
            visits[jj] += 1;

            let d2 = umap::sq_dist(yi, yj);
            let gc = umap::attract_coeff(d2, graph.a, graph.b);
            if gc != 0.0 {
                for t in 0..dims {
                    let g = umap::clip_grad(gc * (yi[t] - yj[t]));
                    dy[ii * dims + t] -= g;
                    dy[jj * dims + t] += g;
                }
            }

            for _ in 0..opts.negative_samples {
                let kk = rng.below(n);
                if kk == ii || kk == jj {
                    continue;
                }
                let yk = &y[kk * dims..kk * dims + dims];
                let rc = umap::repel_coeff(umap::sq_dist(yi, yk), graph.a, graph.b, opts.repulsion);
                for t in 0..dims {
                    dy[ii * dims + t] -= umap::clip_grad(rc * (yi[t] - yk[t]));
                }
            }
        }

        // ── AVERAGE, DO NOT SUM: each point's step independent of how many edges touch it ──
        for i in 0..n {
            if visits[i] > 0 {
                let inv = 1.0 / f64_of(visits[i]);
                for t in 0..dims {
                    dy[i * dims + t] *= inv;
                }
            }
        }

        if want_density
            && epoch >= dens_start
            && let Some((target, dws)) = dens.as_mut()
        {
            dens_corr = density::accumulate_gradient(target, dws, &de, &y, &mut dy, n, dims, opts.density_lambda);
        }

        // the decay lives on the WEIGHTS' step, not on the gradient
        let lr = opts.learning_rate * (1.0 - f64_of(epoch) / f64_of(opts.epochs) * 0.9);
        for i in 0..n {
            // the forward is repeated because the workspace holds only the LAST point's activations
            nn::forward_into(&net, &mut ws, &xs[i * d..i * d + d], &mut scratch[..dims]);
            nn::backward_from_delta(&mut net, &mut ws, &dy[i * dims..i * dims + dims], lr);
        }
    }

    // ── FOLD THE STANDARDISATION INTO THE FIRST LAYER, so the returned network takes RAW rows ──
    fold_input(&mut net, &mean, &sdev);

    // a final forward FROM THE RAW INPUT: the embedding against the final weights, and a check of the fold
    for i in 0..n {
        nn::forward_into(&net, &mut ws, &x[i * d..i * d + d], &mut y[i * dims..i * dims + dims]);
    }

    let mut radii_out = Vec::new();
    if want_density && let Some((target, dws)) = dens.as_mut() {
        let mean_log = density::mean_log_radius(&de, x, n, d);
        radii_out = target.radii(mean_log);
        dens_corr = density::correlation(target, dws, &de, &y, n, dims);
    }

    let shape = shape_of(&net);

    Ok(Result {
        embedding: y,
        weights: flat_weights(&net)?,
        shape,
        a: graph.a,
        b: graph.b,
        n,
        dims,
        local_radii: radii_out,
        density_correlation: dens_corr,
    })
}

// ---- the native ---------------------------------------------------------------------------------------------------

/// pumap(list x, n, d, list hidden, neighbours, dims, min dist, spread, epochs, rate, seed u64, list labels (empty for
/// none), target weight, density lambda, density fraction) -> [dims, a, b, shapeLen, weightLen, shape..., weights...,
/// embedding (n*dims)...] and, when the density term ran, a trailing [correlation, local radii (n)...]; 0 where the
/// Zig bridge answers 0.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn pumap(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginepumap", args, argc, out, |a, vals| {
            a.expect(15)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let Some(hv) = lists::numbers(a, vals, 4)? else {
                return Ok(zero());
            };
            let nb = a.usize(5)?;
            let dims = a.usize(6)?;
            let min_dist = a.f64(7)?;
            let spread = a.f64(8)?;
            let epochs = a.usize(9)?;
            let lr = a.f64(10)?;
            let seed = a.u64(11)?;
            let lv = lists::numbers(a, vals, 12)?;
            let target_weight = a.f64(13)?;
            let dens_lambda = a.f64(14)?;
            let dens_frac = a.f64(15)?;

            if n == 0 || d == 0 {
                return Ok(zero());
            }
            let Some(nd) = n.checked_mul(d) else {
                return Err(rows_too_large(a, "the data's size", n, d));
            };
            if x.len() != nd || dims == 0 || hv.is_empty() {
                return Ok(zero());
            }

            let mut hidden = Vec::with_capacity(hv.len());
            for &v in &hv {
                hidden.push(item_usize(a, 4, v)?);
            }

            let mut labels: Option<Vec<i32>> = None;
            if let Some(l) = lv {
                if l.len() != n {
                    return Ok(zero());
                }
                let mut lb = Vec::with_capacity(n);
                for &v in &l {
                    lb.push(item_i32(a, 12, v)?);
                }
                labels = Some(lb);
            }

            let opts = Options {
                n_neighbors: nb,
                dims,
                min_dist,
                spread: if spread <= 0.0 { 1.0 } else { spread },
                epochs: if epochs == 0 { 400 } else { epochs },
                learning_rate: if lr <= 0.0 { 0.01 } else { lr },
                seed,
                target_weight: if target_weight < 0.0 { 0.5 } else { target_weight },
                density_lambda: if dens_lambda < 0.0 { 0.0 } else { dens_lambda },
                density_frac: if dens_frac <= 0.0 || dens_frac > 1.0 { 0.3 } else { dens_frac },
                ..Options::default()
            };

            // run's first refusals, which Zig answers 0 for whatever else is wrong
            if n < 3 || dims > 8 {
                return Ok(zero());
            }
            // A neighbour count outside 2..n-1 is the graph's refusal, and Zig answers 0 for it too -- but only after
            // entering umap's buildGraph, which counts the build first (umapgraphbuilds): such a call goes through run.
            if nb >= 2 && nb < n {
                // the graph's neighbour search sorts distances: a value that is not finite has no place in that order
                if x.iter().any(|v| !v.is_finite()) {
                    return Err(a.refuse(String::from(
                        "argument 1 holds a value that is not finite, which has no place in the neighbours' order",
                    )));
                }
                if net_size(d, &hidden, dims).is_none() {
                    return Err(too_large(a));
                }
            }

            let Ok(r) = run(&x, n, d, &hidden, labels.as_deref(), opts) else {
                return Ok(zero());
            };
            let mut v = Vec::new();
            v.push(f64_of(r.dims));
            v.push(r.a);
            v.push(r.b);
            v.push(f64_of(r.shape.len()));
            v.push(f64_of(r.weights.len()));
            v.extend_from_slice(&r.shape);
            v.extend_from_slice(&r.weights);
            v.extend_from_slice(&r.embedding);
            if !r.local_radii.is_empty() {
                v.push(r.density_correlation);
                v.extend_from_slice(&r.local_radii);
            }
            Ok(Reply::numbers(v))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::ptsne;
    use super::*;

    /// pumap.zig's blobs: three clusters at 0, 20, 40, from its own LCG
    fn blobs(per: usize, d: usize) -> Vec<f64> {
        let n = per * 3;
        let mut x = vec![0.0; n * d];
        let mut st: u64 = 7;
        let centers = [0.0, 20.0, 40.0];
        for c in 0..3 {
            for q in 0..per {
                let i = c * per + q;
                for j in 0..d {
                    st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    let u = f64_of(usize::try_from(st >> 11).unwrap()) / 9007199254740992.0;
                    x[i * d + j] = centers[c] + (u - 0.5) * 1.0;
                }
            }
        }
        x
    }

    fn opts(n_neighbors: usize, epochs: usize) -> Options {
        Options { n_neighbors, epochs, learning_rate: 0.01, ..Options::default() }
    }

    #[test]
    fn the_transform_is_exact() {
        // ptsne's transform, unchanged, puts every training row back where the fit drew it, to the last bit -- which
        // also checks the fold of the standardisation into the first layer
        let (per, d) = (12, 4);
        let n = per * 3;
        let x = blobs(per, d);
        let r = run(&x, n, d, &[16], None, opts(5, 200)).unwrap();
        assert_eq!(r.embedding.len(), n * 2);
        assert!(r.embedding.iter().all(|v| v.is_finite()));
        let mut back = vec![0.0; n * 2];
        assert_eq!(ptsne::transform(&r.shape, &r.weights, &x, n, &mut back), Ok(2));
        assert_eq!(back, r.embedding);
        assert_eq!(r.shape, vec![4.0, 2.0, 16.0, 2.0, 2.0, 3.0]);
        assert_eq!(Some(r.weights.len()), net_size(4, &[16], 2));
        assert!(r.local_radii.is_empty());
        assert!(r.density_correlation.is_nan());
    }

    #[test]
    fn the_same_seed_gives_the_same_map() {
        let (per, d) = (8, 3);
        let n = per * 3;
        let x = blobs(per, d);
        let a = run(&x, n, d, &[8], None, opts(4, 60)).unwrap();
        let b = run(&x, n, d, &[8], None, opts(4, 60)).unwrap();
        assert_eq!(a.weights, b.weights);
        assert_eq!(a.embedding, b.embedding);
        let c = run(&x, n, d, &[8], None, Options { seed: 5, ..opts(4, 60) }).unwrap();
        assert_ne!(a.weights, c.weights);
    }

    #[test]
    fn supervision_and_density_compose() {
        let (per, d) = (12, 4);
        let n = per * 3;
        let x = blobs(per, d);
        let lab: Vec<i32> = (0..n).map(|i| i32::try_from(i % 2).unwrap()).collect();
        let r = run(&x, n, d, &[16], Some(&lab), Options { target_weight: 0.2, density_lambda: 0.5, ..opts(5, 120) })
            .unwrap();
        assert!(r.embedding.iter().all(|v| v.is_finite()));
        assert_eq!(r.local_radii.len(), n);
        assert!(r.density_correlation.is_finite());
        let mut back = vec![0.0; n * 2];
        ptsne::transform(&r.shape, &r.weights, &x, n, &mut back).unwrap();
        assert_eq!(back, r.embedding);
    }

    #[test]
    fn what_it_refuses() {
        let x = blobs(4, 3);
        assert_eq!(run(&x, 2, 3, &[4], None, opts(2, 10)).err().as_deref(), Some("TooFewPoints"));
        assert_eq!(run(&x, 12, 3, &[], None, opts(2, 10)).err().as_deref(), Some("BadShape"));
        assert_eq!(run(&x, 12, 3, &[4], None, Options { dims: 0, ..opts(2, 10) }).err().as_deref(), Some("BadShape"));
        assert_eq!(run(&x, 12, 3, &[4], None, Options { dims: 9, ..opts(2, 10) }).err().as_deref(), Some("BadShape"));
        // eight output coordinates, the most it takes
        let r = run(&x, 12, 3, &[4], None, Options { dims: 8, ..opts(3, 5) }).unwrap();
        assert_eq!(r.embedding.len(), 12 * 8);
    }

    #[test]
    fn a_zero_width_layer_is_taken_as_zig_takes_it() {
        // the bridge lets a width 0 through: the output is then the output layer's biases, 0, for every row
        let x = blobs(4, 3);
        let r = run(&x, 12, 3, &[0], None, opts(3, 5)).unwrap();
        assert!(r.embedding.iter().all(|v| *v == 0.0));
        assert_eq!(r.weights.len(), 2);
    }
}
