//! PARAMETRIC t-SNE (van der Maaten 2009): a network trained against t-SNE's objective, KL(P || Q), so that the
//! embedding is a FUNCTION and a new point is one forward pass. Ported from `ptsne.zig` at stzlib 9f08c4dec (the file
//! before its tests, line 364), with its two bridge functions of ring_bridge_stats.zig, ring_Ptsne and
//! ring_PtsneTransform, as the natives `ptsne` and `ptsne_transform`.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! P and the KL gradient come from `tsne`, the forward and backward passes from `nn`, the density term from `density`,
//! as in Zig. This file also holds THE NETWORK AS THE THREE PARAMETRIC TRAINERS BUILD IT (ptsne, pumap, the decoder):
//! Xavier-initialised tanh layers and a linear output, flattened per layer as W (units * prev, row-major) then b, and
//! the shape `[n_inputs, n_layers, units1, act1, ...]`. Zig writes that code three times; here it is one section,
//! and it is the only place in the three files that reads the fields of `nn::Layer`.
//!
//! Differences from the Zig:
//! * the layers own their weights (`nn::Layer` holds `w` and `b` as vectors) where Zig's layers are slices of one flat
//!   buffer; the flat list answered is the same numbers in the same order (per layer W, then b);
//! * the scratch row of the backward loop is `dims` wide; Zig's is a fixed `[64]f64`, so Zig stops the host at the
//!   first epoch when dims passes 64, and this answers the fit;
//! * an allocation the caller sizes (the network, P, the KL trace) that cannot be made answers OutOfMemory, as Zig's
//!   allocator does (the bridge then answers 0), rather than stopping the host;
//! * `transform` refuses (an Err) what stops the host in Zig: a shape that is no whole number or past its type, an
//!   activation code past 4 (@enumFromInt), a shape shorter than its layer count, weights shorter than the shape,
//!   input rows fewer than m, an output buffer narrower than the network; a shape whose layer count is so large that
//!   Zig cannot allocate the layer table (where Zig answers 0) is refused too;
//! * the natives, under the input rule (list items not numbers refused; @intFromFloat arguments and list items read as
//!   whole numbers of their type, a fraction refused where Zig truncates it), and refusing where Zig answers a fit that
//!   looks valid and is not: a value of x that is not finite, a NaN perplexity, a learning rate that is not finite after
//!   the bridge's clamp, an infinite density weight (each turns every weight into NaN, after which the KL trace reads 0,
//!   a perfect fit, while the embedding is NaN -- the NaN perplexity passes the range check and fits a P made for no
//!   perplexity at all); a network whose size passes a usize is refused (Zig stops the host);
//! * ptsnetransform refuses a `dims` other than the network's output width: Zig stops the host when it is smaller,
//!   and when it is larger answers m * dims values of which only m * width were written (the rest uninitialised memory,
//!   the written ones packed at the wrong stride).

use super::{density, nn, tsne};
use crate::lists::{self, Reply};
use crate::numeric::{f64_of, index_of};
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal};

/// The options of a fit, with Zig's defaults.
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub perplexity: f64,
    pub dims: usize,
    pub epochs: usize,
    pub learning_rate: f64,
    pub exaggeration: f64,
    pub exaggeration_epochs: usize,
    pub seed: u64,
    /// density preservation (parametric den-SNE); 0 leaves the algorithm as it was
    pub density_lambda: f64,
    /// the final fraction of epochs during which the density term is active
    pub density_frac: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            perplexity: 30.0,
            dims: 2,
            epochs: 400,
            learning_rate: 0.01,
            exaggeration: 12.0,
            exaggeration_epochs: 100,
            seed: 42,
            density_lambda: 0.0,
            density_frac: 0.3,
        }
    }
}

/// A fit: the embedding f(X), the KL per epoch, the trained network (flat weights and shape).
#[derive(Clone, Debug)]
pub struct Result {
    /// n * dims -- f(X) for the training data
    pub embedding: Vec<f64>,
    /// KL per epoch
    pub kl: Vec<f64>,
    /// the trained network, flattened: per layer W (units * prev) then b (units)
    pub weights: Vec<f64>,
    /// [ n_inputs, n_layers, units1, act1, ... ]
    pub shape: Vec<f64>,
    pub n: usize,
    pub dims: usize,
    /// original-space local radius per training point; empty unless density was used
    pub local_radii: Vec<f64>,
    /// correlation between original and embedded log-radii at the end; NaN when the term was never switched on
    pub density_correlation: f64,
}

// ---- the shared pieces of the three parametric trainers -----------------------------------------------------------

/// Zig's error names, which every bridge of this family answers with 0.
pub(super) const OUT_OF_MEMORY: &str = "OutOfMemory";

/// The answer a Zig bridge gives with `rn(p, 0)`: no result.
pub(super) fn zero() -> Reply {
    Reply::Value(Answer::Int(0))
}

/// `n` copies of `v`, or OutOfMemory where Zig's allocator answers it (the bridge then answers 0): Rust's own
/// allocation would stop the host instead.
pub(super) fn filled<T: Clone>(n: usize, v: T) -> std::result::Result<Vec<T>, String> {
    let mut out = Vec::new();
    out.try_reserve_exact(n).map_err(|_| String::from(OUT_OF_MEMORY))?;
    out.resize(n, v);
    Ok(out)
}

/// `n` zeros (Zig allocates them uninitialised; every one is written before it is read).
pub(super) fn zeros(n: usize) -> std::result::Result<Vec<f64>, String> {
    filled(n, 0.0)
}

/// A product of two sizes; the refusal text where Zig's `*` stops the host.
pub(super) fn product(a: usize, b: usize, what: &str) -> std::result::Result<usize, String> {
    a.checked_mul(b).ok_or_else(|| format!("{what} ({a} * {b}) passes the largest size of this machine"))
}

/// A u64 below 2^53 as a double, exactly (the hi/lo split of numeric::f64_of, for a u64).
fn f64_of_u64(v: u64) -> f64 {
    let hi = u32::try_from(v >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(v & 0xFFFF_FFFF).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// The xorshift64 of ptsne.zig, pumap.zig and decoder.zig (three identical copies there, one here).
pub(super) struct Rng {
    state: u64,
}

impl Rng {
    pub(super) fn init(seed: u64) -> Rng {
        Rng { state: if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed } }
    }

    pub(super) fn next(&mut self) -> u64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        self.state
    }

    /// below(m): next() % m, for m >= 1 (pumap's negative sampling)
    pub(super) fn below(&mut self, m: usize) -> usize {
        let m64 = u64::try_from(m).unwrap_or(u64::MAX);
        // the remainder is below m, so it is a usize
        usize::try_from(self.next() % m64).unwrap_or(0)
    }

    pub(super) fn uniform(&mut self) -> f64 {
        f64_of_u64(self.next() >> 11) / 9_007_199_254_740_992.0
    }
}

/// The flat size of a network from `d_in` inputs through `hidden` to `d_out` outputs: per layer units * prev + units;
/// None past usize, where Zig's `total_w += h * prev + h` stops the host.
pub(super) fn net_size(d_in: usize, hidden: &[usize], d_out: usize) -> Option<usize> {
    let mut total: usize = 0;
    let mut prev = d_in;
    for &h in hidden {
        total = total.checked_add(h.checked_mul(prev)?.checked_add(h)?)?;
        prev = h;
    }
    total.checked_add(d_out.checked_mul(prev)?.checked_add(d_out)?)
}

/// An activation's code in the shape, as nn.zig's `enum(u8) { relu, sigmoid, tanh, linear, softmax }` numbers it.
pub(super) fn act_code(kind: &nn::Act) -> f64 {
    match kind {
        nn::Act::Relu => 0.0,
        nn::Act::Sigmoid => 1.0,
        nn::Act::Tanh => 2.0,
        nn::Act::Linear => 3.0,
        nn::Act::Softmax => 4.0,
    }
}

/// The activation of a code; None past 4, where Zig's @enumFromInt stops the host.
fn act_of(code: u8) -> Option<nn::Act> {
    match code {
        0 => Some(nn::Act::Relu),
        1 => Some(nn::Act::Sigmoid),
        2 => Some(nn::Act::Tanh),
        3 => Some(nn::Act::Linear),
        4 => Some(nn::Act::Softmax),
        _ => None,
    }
}

/// THE NETWORK CONVENTION of the parametric family: tanh hidden layers `hidden`, a LINEAR output `d_out` wide (an
/// embedding coordinate is unbounded), Xavier initialisation drawn from `uniform` layer by layer -- every weight of a
/// layer in order, its biases 0.
pub(super) fn xavier_net(
    d_in: usize,
    hidden: &[usize],
    d_out: usize,
    uniform: &mut dyn FnMut() -> f64,
) -> std::result::Result<nn::Net, String> {
    if net_size(d_in, hidden, d_out).is_none() {
        return Err(String::from("the network's size passes the largest size of this machine"));
    }
    let mut plan: Vec<(usize, usize, nn::Act)> = Vec::with_capacity(hidden.len() + 1);
    let mut prev = d_in;
    for &h in hidden {
        plan.push((h, prev, nn::Act::Tanh));
        prev = h;
    }
    plan.push((d_out, prev, nn::Act::Linear));

    let mut layers = Vec::with_capacity(plan.len());
    for (units, prev, kind) in plan {
        let fan_in = f64_of(prev);
        let fan_out = f64_of(units);
        let lim = (6.0 / (fan_in + fan_out)).sqrt();
        let mut w = zeros(units * prev)?;
        for v in w.iter_mut() {
            *v = (uniform() * 2.0 - 1.0) * lim;
        }
        let b = zeros(units)?;
        layers.push(nn::Layer { units, prev, kind, w, b });
    }
    Ok(nn::Net { n_inputs: d_in, layers })
}

/// The network's weights as one flat list: per layer W (units * prev, row-major) then b.
pub(super) fn flat_weights(net: &nn::Net) -> std::result::Result<Vec<f64>, String> {
    let total = net.layers.iter().map(|l| l.w.len() + l.b.len()).sum();
    let mut out = Vec::new();
    out.try_reserve_exact(total).map_err(|_| String::from(OUT_OF_MEMORY))?;
    for l in &net.layers {
        out.extend_from_slice(&l.w);
        out.extend_from_slice(&l.b);
    }
    Ok(out)
}

/// The network's shape: [n_inputs, n_layers, units1, act1, ...].
pub(super) fn shape_of(net: &nn::Net) -> Vec<f64> {
    let mut s = Vec::with_capacity(2 + net.layers.len() * 2);
    s.push(f64_of(net.n_inputs));
    s.push(f64_of(net.layers.len()));
    for l in &net.layers {
        s.push(f64_of(l.units));
        s.push(act_code(&l.kind));
    }
    s
}

/// FOLD AN INPUT STANDARDISATION INTO THE FIRST LAYER, so the network takes RAW rows:
/// w'[u][p] = w[u][p] / s[p], b'[u] = b[u] - sum_p w[u][p] * m[p] / s[p].
pub(super) fn fold_input(net: &mut nn::Net, mean: &[f64], sdev: &[f64]) {
    let l0 = &mut net.layers[0];
    let prev = l0.prev;
    for u in 0..l0.units {
        let mut shift = 0.0;
        for q in 0..prev {
            let w0 = l0.w[u * prev + q];
            shift += w0 * mean[q] / sdev[q];
            l0.w[u * prev + q] = w0 / sdev[q];
        }
        l0.b[u] -= shift;
    }
}

/// FOLD AN OUTPUT STANDARDISATION INTO THE LAST LAYER, so the network answers RAW values:
/// w''[u][q] = w[u][q] * s[u], b''[u] = b[u] * s[u] + m[u].
pub(super) fn fold_output(net: &mut nn::Net, mean: &[f64], sdev: &[f64]) {
    let Some(ln) = net.layers.last_mut() else {
        return;
    };
    let prev = ln.prev;
    for u in 0..ln.units {
        for q in 0..prev {
            ln.w[u * prev + q] *= sdev[u];
        }
        ln.b[u] = ln.b[u] * sdev[u] + mean[u];
    }
}

/// A shape item read with @intFromFloat into usize; the refusal where Zig stops the host or truncates.
fn shape_usize(v: f64, at: usize) -> std::result::Result<usize, String> {
    stz_seam::exact_u64(v)
        .and_then(|x| usize::try_from(x).ok())
        .ok_or_else(|| format!("the shape's item {at} is {v}, which is no whole number of usize"))
}

/// The network a shape and a flat weight list describe, as transform reads it: the layers in order, each W then b.
/// Every case where Zig stops the host is an Err (see the header).
fn net_from(shape: &[f64], weights: &[f64]) -> std::result::Result<nn::Net, String> {
    if shape.len() < 2 {
        return Err(format!("the shape holds {} items, and a network's shape holds at least 2", shape.len()));
    }
    let d = shape_usize(shape[0], 1)?;
    let n_layers = shape_usize(shape[1], 2)?;
    let need = n_layers.checked_mul(2).and_then(|v| v.checked_add(2));
    if need.is_none_or(|k| k > shape.len()) {
        return Err(format!("the shape names {n_layers} layers and holds {} items", shape.len()));
    }
    let mut layers = Vec::with_capacity(n_layers);
    let mut prev = d;
    let mut at: usize = 0;
    for i in 0..n_layers {
        let units = shape_usize(shape[2 + i * 2], 3 + i * 2)?;
        let cv = shape[3 + i * 2];
        let code = stz_seam::exact_u64(cv)
            .and_then(|c| u8::try_from(c).ok())
            .ok_or_else(|| format!("the shape's item {} is {cv}, which is no activation code", 4 + i * 2))?;
        let kind = act_of(code).ok_or_else(|| format!("the shape's item {} is {code}, and no activation has that code", 4 + i * 2))?;
        let nw = product(units, prev, "a layer's weight count")?;
        let end_w = at.checked_add(nw);
        let end_b = end_w.and_then(|e| e.checked_add(units));
        let (Some(end_w), Some(end_b)) = (end_w, end_b) else {
            return Err(String::from("the shape's weight count passes the largest size of this machine"));
        };
        if end_b > weights.len() {
            return Err(format!("the shape needs {end_b} weights to layer {}, and {} were given", i + 1, weights.len()));
        }
        layers.push(nn::Layer { units, prev, kind, w: weights[at..end_w].to_vec(), b: weights[end_w..end_b].to_vec() });
        at = end_b;
        prev = units;
    }
    Ok(nn::Net { n_inputs: d, layers })
}

// ---- ptsne.zig ----------------------------------------------------------------------------------------------------

/// Train a network to embed `x` (n * d). `hidden` gives the hidden layer widths; the output layer is always LINEAR and
/// `dims` wide. Errors as Zig names them: TooFewPoints, BadPerplexity, NoLayers, OutOfMemory.
pub fn run(x: &[f64], n: usize, d: usize, hidden: &[usize], opts: Options) -> std::result::Result<Result, String> {
    if n < 3 {
        return Err(String::from("TooFewPoints"));
    }
    if opts.perplexity < 1.0 || opts.perplexity > f64_of(n - 1) {
        return Err(String::from("BadPerplexity"));
    }
    if hidden.is_empty() {
        return Err(String::from("NoLayers"));
    }
    let dims = opts.dims;

    // ── the network, with XAVIER initialisation ──
    let mut rng = Rng::init(opts.seed);
    let mut net = xavier_net(d, hidden, dims, &mut || rng.uniform())?;

    // ── P, from tsne -- one definition of it in the library ──
    let nn2 = product(n, n, "P's size")?;
    let mut p = zeros(nn2)?;
    tsne::joint_p(x, n, d, opts.perplexity, &mut p);

    let ndims = product(n, dims, "the embedding's size")?;
    let mut y = zeros(ndims)?;
    let mut dy = zeros(ndims)?;
    let mut q_num = zeros(nn2)?;
    let mut ws = nn::Workspace::init(&net);
    let mut kl = zeros(opts.epochs)?;

    // ── DENSITY PRESERVATION, when asked for: built from the same symmetrised P the KL term uses ──
    let want_density = opts.density_lambda > 0.0 && n >= 3;
    let mut dens: Option<(density::Target, density::Workspace)> = None;
    let mut dens_corr = f64::NAN;
    let mut dens_start = opts.epochs;
    if want_density {
        let target = density::build_target_dense(&p, x, n, d);
        let dws = density::Workspace::init(n);
        // Zig's @min(@max(frac, 0), 1): a NaN fraction reads as 0, as f64::max reads it
        let frac = opts.density_frac.max(0.0).min(1.0);
        let on_for = f64_of(opts.epochs) * frac;
        // on_for is in [0, epochs]: its truncation is a usize
        dens_start = opts.epochs.saturating_sub(index_of(on_for.trunc()).unwrap_or(usize::MAX));
        dens = Some((target, dws));
    }

    let mut scratch = zeros(dims)?;
    for epoch in 0..opts.epochs {
        // forward everything, with the weights fixed for the whole pass
        for i in 0..n {
            nn::forward_into(&net, &mut ws, &x[i * d..i * d + d], &mut y[i * dims..i * dims + dims]);
        }

        let scale = if epoch < opts.exaggeration_epochs { opts.exaggeration } else { 1.0 };
        kl[epoch] = tsne::kl_gradient(&p, &y, n, dims, scale, &mut q_num, &mut dy);

        // straight into `dy`, the network's OUTPUT DELTA
        if want_density
            && epoch >= dens_start
            && let Some((target, dws)) = dens.as_mut()
        {
            dens_corr = density::accumulate_gradient_dense(target, dws, &p, &y, &mut dy, n, dims, opts.density_lambda);
        }

        // push each point's share of the gradient back through the network; the forward is repeated because the
        // workspace holds only the LAST point's activations
        for i in 0..n {
            nn::forward_into(&net, &mut ws, &x[i * d..i * d + d], &mut scratch[..dims]);
            nn::backward_from_delta(&mut net, &mut ws, &dy[i * dims..i * dims + dims], opts.learning_rate);
        }
    }

    // a final forward, so the reported embedding matches the FINAL weights
    for i in 0..n {
        nn::forward_into(&net, &mut ws, &x[i * d..i * d + d], &mut y[i * dims..i * dims + dims]);
    }

    let shape = shape_of(&net);

    let mut radii_out = Vec::new();
    if want_density && let Some((target, dws)) = dens.as_mut() {
        let mean_log = density::mean_log_radius_dense(&p, x, n, d);
        radii_out = target.radii(mean_log);
        // measured against the FINAL forward pass
        dens_corr = density::correlation_dense(target, dws, &p, &y, n, dims);
    }

    Ok(Result {
        embedding: y,
        kl,
        weights: flat_weights(&net)?,
        shape,
        n,
        dims,
        local_radii: radii_out,
        density_correlation: dens_corr,
    })
}

/// Place new points: ONE FORWARD PASS of the network `shape` and `weights` describe, m rows of `new_x` into `out` (row
/// i at i * width). Answers the width of a row of `out`, the network's last layer (the input width when it has no
/// layer). An Err where Zig stops the host (see the header).
pub fn transform(
    shape: &[f64],
    weights: &[f64],
    new_x: &[f64],
    m: usize,
    out: &mut [f64],
) -> std::result::Result<usize, String> {
    let net = net_from(shape, weights)?;
    let d = net.n_inputs;
    let width = net.layers.last().map_or(d, |l| l.units);
    let need_in = product(m, d, "the rows' size")?;
    if need_in > new_x.len() {
        return Err(format!("{m} rows of {d} need {need_in} values, and {} were given", new_x.len()));
    }
    let need_out = product(m, width, "the answer's size")?;
    if need_out > out.len() {
        return Err(format!("{m} rows of {width} need {need_out} values, and the answer holds {}", out.len()));
    }
    let mut ws = nn::Workspace::init(&net);
    for i in 0..m {
        nn::forward_into(&net, &mut ws, &new_x[i * d..i * d + d], &mut out[i * width..i * width + width]);
    }
    Ok(width)
}

// ---- the natives --------------------------------------------------------------------------------------------------

/// A list item the bridge reads with @intFromFloat into usize: a whole number of that type, or refused.
pub(super) fn item_usize(a: &Args, k: usize, v: f64) -> std::result::Result<usize, Refusal> {
    stz_seam::exact_u64(v)
        .and_then(|x| usize::try_from(x).ok())
        .ok_or_else(|| a.refuse(format!("argument {k} holds {v}, which is no whole number of usize")))
}

/// A list item the bridge reads with @intFromFloat into i32: a whole number of that type, or refused.
pub(super) fn item_i32(a: &Args, k: usize, v: f64) -> std::result::Result<i32, Refusal> {
    stz_seam::exact_i64(v)
        .and_then(|x| i32::try_from(x).ok())
        .ok_or_else(|| a.refuse(format!("argument {k} holds {v}, which is no whole number of i32")))
}

/// The refusal of a network whose size passes a usize (Zig's `total_w` stops the host).
pub(super) fn too_large(a: &Args) -> Refusal {
    a.refuse(String::from("the network's size passes the largest size of this machine"))
}

/// The refusal of n * d past a usize (Zig's `x.len != n * d` stops the host).
pub(super) fn rows_too_large(a: &Args, what: &str, n: usize, d: usize) -> Refusal {
    a.refuse(format!("{what}: {n} * {d} passes the largest size of this machine"))
}

/// ptsne(list x, n, d, list hidden, perplexity, dims, epochs, rate, seed u64, density lambda, density fraction)
/// -> [dims, epochs, shapeLen, weightLen, kl..., shape..., weights..., embedding (n*dims)...] and, when the density
/// term ran, a trailing [correlation, local radii (n)...]; 0 where the Zig bridge answers 0.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn ptsne(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineptsne", args, argc, out, |a, vals| {
            a.expect(11)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let Some(hv) = lists::numbers(a, vals, 4)? else {
                return Ok(zero());
            };
            let perp = a.f64(5)?;
            let dims = a.usize(6)?;
            let epochs = a.usize(7)?;
            let lr = a.f64(8)?;
            let seed = a.u64(9)?;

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
                if v < 1.0 {
                    return Ok(zero());
                }
                hidden.push(item_usize(a, 4, v)?);
            }
            let dens_lambda = a.f64(10)?;
            let dens_frac = a.f64(11)?;

            let opts = Options {
                perplexity: perp,
                dims,
                epochs: if epochs == 0 { 400 } else { epochs },
                learning_rate: if lr <= 0.0 { 0.01 } else { lr },
                seed,
                density_lambda: if dens_lambda < 0.0 { 0.0 } else { dens_lambda },
                density_frac: if dens_frac <= 0.0 || dens_frac > 1.0 { 0.3 } else { dens_frac },
                ..Options::default()
            };

            // run's own refusals first, in its order: Zig answers 0 for them whatever else is wrong
            if n < 3 || opts.perplexity < 1.0 || opts.perplexity > f64_of(n - 1) {
                return Ok(zero());
            }
            // what Zig fits into an answer that looks valid and is not (see the header)
            if opts.perplexity.is_nan() {
                return Err(a.refuse(String::from("argument 5 is NaN, and a perplexity is wanted")));
            }
            if x.iter().any(|v| !v.is_finite()) {
                return Err(a.refuse(String::from(
                    "argument 1 holds a value that is not finite, which turns every weight into NaN while the KL reads 0",
                )));
            }
            if !opts.learning_rate.is_finite() {
                return Err(a.refuse(format!("argument 8 is {lr}, and a finite learning rate is wanted")));
            }
            if opts.density_lambda.is_infinite() {
                return Err(a.refuse(format!("argument 10 is {dens_lambda}, and a finite density weight is wanted")));
            }
            if net_size(d, &hidden, dims).is_none() {
                return Err(too_large(a));
            }

            let Ok(r) = run(&x, n, d, &hidden, opts) else {
                return Ok(zero());
            };
            let mut v = Vec::new();
            v.push(f64_of(r.dims));
            v.push(f64_of(r.kl.len()));
            v.push(f64_of(r.shape.len()));
            v.push(f64_of(r.weights.len()));
            v.extend_from_slice(&r.kl);
            v.extend_from_slice(&r.shape);
            v.extend_from_slice(&r.weights);
            v.extend_from_slice(&r.embedding);
            // APPENDED, and only when density was asked for
            if !r.local_radii.is_empty() {
                v.push(r.density_correlation);
                v.extend_from_slice(&r.local_radii);
            }
            Ok(Reply::numbers(v))
        })
    }
}

/// ptsnetransform(list shape, list weights, list x, m usize, dims usize) -> m * dims, the embedding of new points; 0
/// where the Zig bridge answers 0. The decoder's inverse is this native with the decoder's network.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn ptsne_transform(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineptsnetransform", args, argc, out, |a, vals| {
            a.expect(5)?;
            let Some(shape) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let Some(weights) = lists::numbers(a, vals, 2)? else {
                return Ok(zero());
            };
            let Some(x) = lists::numbers(a, vals, 3)? else {
                return Ok(zero());
            };
            let m = a.usize(4)?;
            let dims = a.usize(5)?;
            if shape.len() < 4 || m == 0 || dims == 0 {
                return Ok(zero());
            }
            let Some(len) = m.checked_mul(dims) else {
                return Err(rows_too_large(a, "the answer's size", m, dims));
            };
            let Ok(mut out_c) = zeros(len) else {
                return Ok(zero());
            };
            match transform(&shape, &weights, &x, m, &mut out_c) {
                Err(e) => Err(a.refuse(e)),
                Ok(width) if width != dims => Err(a.refuse(format!(
                    "the network answers {width} coordinates a point, and argument 5 asks for {dims}"
                ))),
                Ok(_) => Ok(Reply::numbers(out_c)),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blobs(per: usize, d: usize) -> Vec<f64> {
        let n = per * 3;
        let mut x = vec![0.0; n * d];
        let mut rng = Rng::init(7);
        let centers = [0.0, 20.0, 40.0];
        for c in 0..3 {
            for k in 0..per {
                let i = c * per + k;
                for j in 0..d {
                    x[i * d + j] = centers[c] + rng.uniform() * 0.5;
                }
            }
        }
        x
    }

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

    fn opts(perplexity: f64, epochs: usize) -> Options {
        Options { perplexity, epochs, ..Options::default() }
    }

    #[test]
    fn the_rng_is_ptsne_zigs_xorshift() {
        // seed 0 is replaced by the golden ratio constant; one step by hand: s ^= s<<13, s ^= s>>7, s ^= s<<17
        let mut r = Rng::init(1);
        let mut s: u64 = 1;
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        assert_eq!(r.next(), s);
        assert_eq!(Rng::init(0).state, 0x9E37_79B9_7F4A_7C15);
        let mut u = Rng::init(42);
        for _ in 0..1000 {
            let v = u.uniform();
            assert!((0.0..1.0).contains(&v));
        }
        assert!(Rng::init(9).below(7) < 7);
    }

    #[test]
    fn the_objective_goes_down() {
        let (per, d) = (12, 5);
        let n = per * 3;
        let x = blobs(per, d);
        let r = run(&x, n, d, &[20, 10], Options { learning_rate: 0.02, ..opts(5.0, 400) }).unwrap();
        // Zig's test asserts kl[399] < kl[150]. MEASURED here: after exaggeration the KL is a noisy plateau, 1.31 to
        // 1.39 in ten-epoch means with no trend, so two points on it compare either way at the slightest difference
        // in the arithmetic (this file's Rng and tsne's P are the Zig's, and since zmath so are exp, log and tanh; the
        // comparison is still not asserted). What is robust: the exaggerated objective ends at epoch 100, and the KL
        // drops by an order of magnitude there ...
        assert!(r.kl[99] > 10.0 * r.kl[100]);
        assert!(r.kl.iter().all(|v| *v >= 0.0 && v.is_finite()));
        // ... and without exaggeration the objective goes down: about 1.5 at the start, about 1.3 at the end
        let plain = run(&x, n, d, &[20, 10], Options { learning_rate: 0.02, exaggeration_epochs: 0, ..opts(5.0, 400) })
            .unwrap();
        let tail = plain.kl[350..].iter().sum::<f64>() / 50.0;
        assert!(tail < 0.95 * plain.kl[0], "start {} end {tail}", plain.kl[0]);
        assert!(r.embedding.iter().all(|v| v.is_finite()));
        assert_eq!(r.embedding.len(), n * 2);
        assert_eq!(r.kl.len(), 400);
        // [d, layers, 20 tanh, 10 tanh, 2 linear]
        assert_eq!(r.shape, vec![5.0, 3.0, 20.0, 2.0, 10.0, 2.0, 2.0, 3.0]);
        assert_eq!(r.weights.len(), 20 * 5 + 20 + 10 * 20 + 10 + 2 * 10 + 2);
        assert_eq!(Some(r.weights.len()), net_size(5, &[20, 10], 2));
        assert!(r.local_radii.is_empty());
        assert!(r.density_correlation.is_nan());
    }

    #[test]
    fn transform_is_a_function() {
        // transforming the TRAINING data reproduces the training embedding to the last bit
        let (per, d) = (12, 5);
        let n = per * 3;
        let x = blobs(per, d);
        let r = run(&x, n, d, &[20, 10], Options { learning_rate: 0.02, ..opts(5.0, 300) }).unwrap();
        let mut back = vec![0.0; n * 2];
        assert_eq!(transform(&r.shape, &r.weights, &x, n, &mut back), Ok(2));
        assert_eq!(r.embedding, back);
        // and it is stateless and repeatable
        let nx = [0.2, 0.2, 0.2, 0.2, 0.2];
        let (mut o1, mut o2) = ([0.0; 2], [0.0; 2]);
        transform(&r.shape, &r.weights, &nx, 1, &mut o1).unwrap();
        transform(&r.shape, &r.weights, &nx, 1, &mut o2).unwrap();
        assert_eq!(o1, o2);
    }

    #[test]
    fn the_same_seed_gives_the_same_network() {
        let (per, d) = (8, 4);
        let n = per * 3;
        let x = blobs(per, d);
        let a = run(&x, n, d, &[10], Options { seed: 3, ..opts(4.0, 100) }).unwrap();
        let b = run(&x, n, d, &[10], Options { seed: 3, ..opts(4.0, 100) }).unwrap();
        assert_eq!(a.weights, b.weights);
        let c = run(&x, n, d, &[10], Options { seed: 4, ..opts(4.0, 100) }).unwrap();
        assert_ne!(a.weights, c.weights);
    }

    #[test]
    fn what_it_refuses() {
        let x = [0.0, 0.0, 1.0, 1.0, 2.0, 2.0, 3.0, 3.0, 4.0, 4.0];
        assert_eq!(run(&x, 5, 2, &[4], opts(30.0, 400)).err().as_deref(), Some("BadPerplexity"));
        assert_eq!(run(&x, 2, 2, &[4], opts(1.0, 400)).err().as_deref(), Some("TooFewPoints"));
        assert_eq!(run(&x, 5, 2, &[], opts(2.0, 400)).err().as_deref(), Some("NoLayers"));
        // NaN passes the range check in Zig, as here (the native refuses it)
        assert!(run(&x, 5, 2, &[4], opts(f64::NAN, 3)).is_ok());
    }

    #[test]
    fn lambda_zero_is_exactly_the_ordinary_fit() {
        let (per, d) = (10, 3);
        let n = per * 2;
        let x = two_densities(per, d);
        let plain = run(&x, n, d, &[8], opts(5.0, 200)).unwrap();
        let zero = run(&x, n, d, &[8], Options { density_lambda: 0.0, ..opts(5.0, 200) }).unwrap();
        assert_eq!(plain.embedding, zero.embedding);
        assert!(zero.local_radii.is_empty());
        assert!(zero.density_correlation.is_nan());
    }

    #[test]
    fn the_exactness_holds_whatever_the_density_term_did() {
        let (per, d) = (15, 4);
        let n = per * 2;
        let x = two_densities(per, d);
        let r = run(&x, n, d, &[12, 12], Options { density_lambda: 1.0, ..opts(6.0, 300) }).unwrap();
        assert_eq!(r.local_radii.len(), n);
        assert!(r.local_radii.iter().all(|v| *v > 0.0));
        assert!(r.density_correlation.is_finite());
        let mut one = [0.0; 2];
        transform(&r.shape, &r.weights, &x[..d], 1, &mut one).unwrap();
        assert_eq!(r.embedding[0], one[0]);
        assert_eq!(r.embedding[1], one[1]);
    }

    #[test]
    fn dims_past_zigs_scratch_buffer_answer_whole() {
        // Zig's backward loop slices a fixed [64]f64 by dims; here the scratch is dims wide
        let (per, d) = (4, 3);
        let n = per * 3;
        let x = blobs(per, d);
        let r = run(&x, n, d, &[4], Options { dims: 65, ..opts(3.0, 2) }).unwrap();
        assert_eq!(r.embedding.len(), n * 65);
        assert_eq!(r.shape[r.shape.len() - 2], 65.0);
    }

    #[test]
    fn transform_by_hand() {
        // d 2, one linear unit: 2*1 + 3*1 + 1 = 6
        let mut out = [0.0; 1];
        assert_eq!(transform(&[2.0, 1.0, 1.0, 3.0], &[2.0, 3.0, 1.0], &[1.0, 1.0], 1, &mut out), Ok(1));
        assert_eq!(out[0], 6.0);
        // the same unit through tanh, then a linear 2-wide output: [tanh(6) * 0.5 + 1, tanh(6) * -1 + 0]
        let mut out2 = [0.0; 4];
        let w = [2.0, 3.0, 1.0, 0.5, -1.0, 1.0, 0.0];
        let shape = [2.0, 2.0, 1.0, 2.0, 2.0, 3.0];
        assert_eq!(transform(&shape, &w, &[1.0, 1.0, 0.0, 0.0], 2, &mut out2), Ok(2));
        // nn's tanh is zmath's (std.math.tanh, ported), so the last bit is asserted
        let t = super::super::zmath::tanh(6.0);
        assert_eq!(out2[0], 1.0 + t * 0.5);
        assert_eq!(out2[1], 0.0 + t * -1.0);
        let t0 = super::super::zmath::tanh(1.0);
        assert_eq!(out2[2], 1.0 + t0 * 0.5);
        assert_eq!(out2[3], 0.0 + t0 * -1.0);
        // no layer at all: the identity, as Zig's forward pass of an empty network is
        let mut id = [0.0; 3];
        assert_eq!(transform(&[3.0, 0.0, 0.0, 0.0], &[], &[1.0, 2.0, 3.0], 1, &mut id), Ok(3));
        assert_eq!(id, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn transform_refuses_what_stops_zig() {
        let mut out = [0.0; 4];
        // activation code 5: @enumFromInt stops the host
        assert!(transform(&[2.0, 1.0, 1.0, 5.0], &[2.0, 3.0, 1.0], &[1.0, 1.0], 1, &mut out).is_err());
        // a fraction, a negative, NaN in the shape
        assert!(transform(&[2.5, 1.0, 1.0, 3.0], &[2.0, 3.0, 1.0], &[1.0, 1.0], 1, &mut out).is_err());
        assert!(transform(&[2.0, -1.0, 1.0, 3.0], &[2.0, 3.0, 1.0], &[1.0, 1.0], 1, &mut out).is_err());
        assert!(transform(&[2.0, 1.0, f64::NAN, 3.0], &[2.0, 3.0, 1.0], &[1.0, 1.0], 1, &mut out).is_err());
        // a shape shorter than its layer count
        assert!(transform(&[2.0, 2.0, 1.0, 3.0], &[2.0, 3.0, 1.0], &[1.0, 1.0], 1, &mut out).is_err());
        // too few weights
        assert!(transform(&[2.0, 1.0, 1.0, 3.0], &[2.0, 3.0], &[1.0, 1.0], 1, &mut out).is_err());
        // too few rows
        assert!(transform(&[2.0, 1.0, 1.0, 3.0], &[2.0, 3.0, 1.0], &[1.0, 1.0, 1.0], 2, &mut out).is_err());
        // an answer narrower than the network
        assert!(transform(&[2.0, 1.0, 4.0, 3.0], &[0.0; 12], &[1.0, 1.0], 1, &mut out[..2]).is_err());
        // longer weights and a longer shape are read as far as the shape goes, as Zig reads them
        assert_eq!(transform(&[2.0, 1.0, 1.0, 3.0, 9.0], &[2.0, 3.0, 1.0, 7.0], &[1.0, 1.0], 1, &mut out), Ok(1));
        assert_eq!(out[0], 6.0);
    }

    #[test]
    fn net_size_overflows_where_zig_stops() {
        assert_eq!(net_size(5, &[20, 10], 2), Some(352));
        assert_eq!(net_size(2, &[usize::MAX / 2], 2), None);
        assert_eq!(net_size(1, &[1 << 33, 1 << 33], 2), None);
        assert!(xavier_net(1, &[1 << 33, 1 << 33], 2, &mut || 0.5).is_err());
    }
}
