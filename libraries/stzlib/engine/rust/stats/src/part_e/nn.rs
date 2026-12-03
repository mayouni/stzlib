//! Backpropagation for a dense multilayer perceptron: per-sample gradient descent with the Ring trainer's pairing of
//! output activation and loss (softmax with categorical cross-entropy, sigmoid with binary cross-entropy, anything
//! else with squared error), the next layer's delta computed before the weights it depends on move, and the loss the
//! Ring version reported. Ported from `engine/src/nn.zig` at stzlib 9f08c4dec (its production code, lines 1-375),
//! function for function: `train` (the supervised path, which decoder.zig calls) and the two halves a non-supervised
//! loss needs -- `forward_into`, then `backward_from_delta` with a supplied output gradient -- which parametric t-SNE
//! and parametric UMAP call; and `predict`.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! The arithmetic is Zig's, in Zig's order: each pre-activation is the bias plus the weights times the previous
//! activations, one term after another; each weight moves by lr * delta * activation. The forward step of a layer and
//! the backward sweep are written once here and shared by `train`, `forward_into`, `backward_from_delta` and `predict`,
//! where nn.zig writes the same lines out in each.
//!
//! Mapped as the brief of part (e) maps every Zig file: the allocator arguments are dropped; a Layer OWNS its weights
//! and biases (`Vec<f64>`, where the Zig layer holds slices into one buffer its caller allocated) and a Net owns its
//! layers; the Workspace holds one `Vec` per layer for the activations and the pre-activations (`acts`, `zs`) where the
//! Zig holds slices into two flat stores (`acts_store`, `zs_store`, not carried); `deinit` is kept and does nothing,
//! the memory being freed when the value drops. The activation tags are `Act::Relu` and so on, numbered as the Zig's.
//!
//! The exponential, the logarithm and tanh are the Zig's own, from `super::zmath`: compiler_rt's `@exp` and `@log` and
//! std.math.tanh, so a weight or a loss is the Zig's to the last bit over every epoch. Part (c)'s nntrain native calls
//! `train` here, as the Zig bridge calls nn.zig's.
//!
//! Differences from the Zig:
//! * a shape that does not fit -- a layer whose `prev` is not the width before it, a weight vector too short, an input
//!   or a target list too short, fewer losses than epochs -- panics, which the seam turns into a refusal, where Zig
//!   ReleaseSafe stops the host;
//! * the scratch buffers start at zero (Zig leaves them undefined; every value read was written first).

use super::zmath;
use crate::numeric::f64_of;

/// A layer's activation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Act {
    Relu = 0,
    Sigmoid = 1,
    Tanh = 2,
    Linear = 3,
    Softmax = 4,
}

/// Past this pre-activation the sigmoid answers exactly 1 (below its negation, 0).
pub const SATURATION: f64 = 35.0;

fn act(kind: Act, z: f64) -> f64 {
    match kind {
        Act::Relu => {
            if z > 0.0 {
                z
            } else {
                0.0
            }
        }
        Act::Sigmoid => {
            if z > SATURATION {
                1.0
            } else if z < -SATURATION {
                0.0
            } else {
                1.0 / (1.0 + zmath::exp(-z))
            }
        }
        Act::Tanh => zmath::tanh(z),
        // softmax is a whole-layer activation, applied after the per-unit pass; linear here matches the Ring code
        Act::Linear | Act::Softmax => z,
    }
}

fn act_deriv(kind: Act, z: f64, a: f64) -> f64 {
    match kind {
        Act::Relu => {
            if z > 0.0 {
                1.0
            } else {
                0.0
            }
        }
        Act::Sigmoid => a * (1.0 - a),
        Act::Tanh => 1.0 - a * a,
        Act::Linear | Act::Softmax => 1.0,
    }
}

/// Numerically stable softmax: the maximum subtracted before exponentiating.
fn softmax_into(z: &[f64], out: &mut [f64]) {
    let mut mx = z[0];
    for v in &z[1..] {
        if *v > mx {
            mx = *v;
        }
    }
    let mut sum = 0.0;
    for (i, v) in z.iter().enumerate() {
        let e = zmath::exp(v - mx);
        out[i] = e;
        sum += e;
    }
    for v in out.iter_mut() {
        *v /= sum;
    }
}

/// One dense layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub units: usize,
    pub prev: usize,
    pub kind: Act,
    /// units * prev, row-major: w[u * prev + p]
    pub w: Vec<f64>,
    pub b: Vec<f64>,
}

/// A network: its input width and its layers, first to last.
#[derive(Clone, Debug, PartialEq)]
pub struct Net {
    pub n_inputs: usize,
    pub layers: Vec<Layer>,
}

/// Scratch for one forward/backward pass, allocated once per run rather than once per sample.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    /// the activations, layers + 1 rows of max_units (the input is acts[0])
    pub acts: Vec<Vec<f64>>,
    /// the pre-activations, one row of max_units per layer
    pub zs: Vec<Vec<f64>>,
    pub delta: Vec<f64>,
    pub next_delta: Vec<f64>,
    /// the widest of the input and every layer
    pub max_units: usize,
}

impl Workspace {
    pub fn init(net: &Net) -> Workspace {
        let nl = net.layers.len();
        let mut max_units = net.n_inputs;
        for l in &net.layers {
            if l.units > max_units {
                max_units = l.units;
            }
        }
        Workspace {
            acts: vec![vec![0.0; max_units]; nl + 1],
            zs: vec![vec![0.0; max_units]; nl],
            delta: vec![0.0; max_units],
            next_delta: vec![0.0; max_units],
            max_units,
        }
    }

    /// Kept for the line-for-line port: the buffers are freed when the Workspace drops.
    pub fn deinit(&mut self) {}
}

/// One layer forward: the pre-activations into `zs`, the activations into `next` (softmax over the whole layer after
/// the per-unit pass, as nn.zig runs it).
fn layer_forward(l: &Layer, a_prev: &[f64], zs: &mut [f64], next: &mut [f64]) {
    for u in 0..l.units {
        let row = &l.w[u * l.prev..][..l.prev];
        // Zig's `for (row, a_prev)` stops the host when the two lengths differ
        assert_eq!(row.len(), a_prev.len(), "a layer of {} inputs after a width of {}", l.prev, a_prev.len());
        let mut z = l.b[u];
        for (wv, av) in row.iter().zip(a_prev) {
            z += wv * av;
        }
        zs[u] = z;
        next[u] = act(l.kind, z);
    }
    if l.kind == Act::Softmax {
        softmax_into(&zs[..l.units], &mut next[..l.units]);
    }
}

/// Every layer forward from the input already in acts[0].
fn forward_layers(net: &Net, acts: &mut [Vec<f64>], zs: &mut [Vec<f64>]) {
    let mut prev_len = net.n_inputs;
    for (li, l) in net.layers.iter().enumerate() {
        let (lo, hi) = acts.split_at_mut(li + 1);
        layer_forward(l, &lo[li][..prev_len], &mut zs[li], &mut hi[0]);
        prev_len = l.units;
    }
}

/// The backward sweep from the output delta in `delta`, last layer first, one gradient step on every weight: the next
/// layer's delta first, while these weights are still the ones that produced the forward pass.
fn backward_layers(layers: &mut [Layer], acts: &[Vec<f64>], zs: &[Vec<f64>], delta: &mut [f64], next_delta: &mut [f64], lr: f64) {
    let mut li = layers.len();
    while li > 0 {
        li -= 1;
        if li > 0 {
            let prev_kind = layers[li - 1].kind;
            let l = &layers[li];
            for pidx in 0..l.prev {
                let mut d = 0.0;
                for u in 0..l.units {
                    d += l.w[u * l.prev + pidx] * delta[u];
                }
                d *= act_deriv(prev_kind, zs[li - 1][pidx], acts[li][pidx]);
                next_delta[pidx] = d;
            }
        }

        let l = &mut layers[li];
        let a_prev = &acts[li][..l.prev];
        for u in 0..l.units {
            let du = delta[u];
            let row = &mut l.w[u * l.prev..][..l.prev];
            for (pidx, av) in a_prev.iter().enumerate() {
                row[pidx] -= lr * du * av;
            }
            l.b[u] -= lr * du;
        }

        if li > 0 {
            delta[..l.prev].copy_from_slice(&next_delta[..l.prev]);
        }
    }
}

/// Trains in place by stochastic gradient descent, sample after sample (reordering the data changes the result).
/// `losses` receives one entry per epoch: the accumulated loss divided by the sample count, as Ring did it. Nothing is
/// done for a net with no layer or for no sample.
#[allow(clippy::too_many_arguments)]
pub fn train(
    net: &mut Net,
    inputs: &[f64],
    targets: &[f64],
    n_samples: usize,
    n_out: usize,
    lr: f64,
    epochs: usize,
    losses: &mut [f64],
) {
    let nl = net.layers.len();
    if nl == 0 || n_samples == 0 {
        return;
    }
    let mut ws = Workspace::init(net);
    let n_in = net.n_inputs;

    for e in 0..epochs {
        let mut loss = 0.0;
        for s in 0..n_samples {
            ws.acts[0][..n_in].copy_from_slice(&inputs[s * n_in..][..n_in]);

            // forward
            forward_layers(net, &mut ws.acts, &mut ws.zs);

            // the output delta, paired with the loss
            let out = &ws.acts[nl][..n_out];
            let tgt = &targets[s * n_out..][..n_out];
            let out_kind = net.layers[nl - 1].kind;
            for o in 0..n_out {
                let err = out[o] - tgt[o];
                match out_kind {
                    Act::Softmax => {
                        if tgt[o] > 0.0 {
                            let mut a = out[o];
                            if a < 1e-12 {
                                a = 1e-12;
                            }
                            loss += -tgt[o] * zmath::log(a);
                        }
                        ws.delta[o] = err;
                    }
                    Act::Sigmoid => {
                        loss += err * err;
                        ws.delta[o] = err;
                    }
                    _ => {
                        loss += err * err;
                        ws.delta[o] = err * act_deriv(out_kind, ws.zs[nl - 1][o], out[o]);
                    }
                }
            }

            // backward
            backward_layers(&mut net.layers, &ws.acts, &ws.zs, &mut ws.delta, &mut ws.next_delta, lr);
        }
        losses[e] = loss / f64_of(n_samples);
    }
}

/// Forwards one sample, leaving the activations in `ws` for a later backward pass; writes the output layer into `out`.
pub fn forward_into(net: &Net, ws: &mut Workspace, input: &[f64], out: &mut [f64]) {
    let nl = net.layers.len();
    ws.acts[0][..net.n_inputs].copy_from_slice(input);
    forward_layers(net, &mut ws.acts, &mut ws.zs);
    let prev_len = net.layers.last().map_or(net.n_inputs, |l| l.units);
    out[..prev_len].copy_from_slice(&ws.acts[nl][..prev_len]);
}

/// Pushes a SUPPLIED output gradient (dL/dz of the output layer) back through the network and takes one gradient step.
/// `ws` must hold the activations of the matching `forward_into`.
pub fn backward_from_delta(net: &mut Net, ws: &mut Workspace, out_delta: &[f64], lr: f64) {
    ws.delta[..out_delta.len()].copy_from_slice(out_delta);
    backward_layers(&mut net.layers, &ws.acts, &ws.zs, &mut ws.delta, &mut ws.next_delta, lr);
}

/// One forward pass, for prediction, through two alternating scratch rows and one for the pre-activations (each at
/// least as wide as the widest layer); writes the output layer into `out`.
pub fn predict(
    net: &Net,
    input: &[f64],
    scratch_a: &mut [f64],
    scratch_b: &mut [f64],
    scratch_z: &mut [f64],
    out: &mut [f64],
) {
    let mut cur = scratch_a;
    let mut nxt = scratch_b;
    cur[..net.n_inputs].copy_from_slice(input);
    let mut prev_len = net.n_inputs;
    for l in &net.layers {
        layer_forward(l, &cur[..prev_len], scratch_z, nxt);
        std::mem::swap(&mut cur, &mut nxt);
        prev_len = l.units;
    }
    out[..prev_len].copy_from_slice(&cur[..prev_len]);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_net(n_in: usize, specs: &[(usize, Act)]) -> Net {
        let mut layers = Vec::new();
        let mut prev = n_in;
        for (u, k) in specs {
            layers.push(Layer { units: *u, prev, kind: *k, w: vec![0.0; u * prev], b: vec![0.0; *u] });
            prev = *u;
        }
        Net { n_inputs: n_in, layers }
    }

    fn lehmer(seed: &mut u64) -> f64 {
        *seed = seed.wrapping_mul(16807) % 2_147_483_647;
        (f64::from(u32::try_from(*seed).unwrap_or(0)) / 2147483647.0 - 0.5) * 2.0
    }

    #[test]
    fn xor_is_learned() {
        let mut net = make_net(2, &[(4, Act::Tanh), (1, Act::Sigmoid)]);
        let mut seed: u64 = 42;
        for l in &mut net.layers {
            for v in &mut l.w {
                *v = lehmer(&mut seed);
            }
            for v in &mut l.b {
                *v = lehmer(&mut seed);
            }
        }
        let x = [0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0];
        let y = [0.0, 1.0, 1.0, 0.0];
        let mut losses = vec![0.0; 3000];
        train(&mut net, &x, &y, 4, 1, 0.5, 3000, &mut losses);
        assert!(losses[2999] < losses[0]);
        assert!(losses[2999] < 0.01);

        let (mut a, mut b, mut z, mut out) = ([0.0; 8], [0.0; 8], [0.0; 8], [0.0; 1]);
        predict(&net, &[0.0, 0.0], &mut a, &mut b, &mut z, &mut out);
        assert!(out[0] < 0.5);
        predict(&net, &[0.0, 1.0], &mut a, &mut b, &mut z, &mut out);
        assert!(out[0] > 0.5);
        predict(&net, &[1.0, 0.0], &mut a, &mut b, &mut z, &mut out);
        assert!(out[0] > 0.5);
        predict(&net, &[1.0, 1.0], &mut a, &mut b, &mut z, &mut out);
        assert!(out[0] < 0.5);

        // forward_into answers what predict answers, from the same weights
        let mut ws = Workspace::init(&net);
        let mut o2 = [0.0; 1];
        forward_into(&net, &mut ws, &[1.0, 1.0], &mut o2);
        assert_eq!(o2, out);
    }

    #[test]
    fn the_loss_goes_down() {
        let mut net = make_net(2, &[(3, Act::Tanh), (1, Act::Sigmoid)]);
        for l in &mut net.layers {
            for (i, v) in l.w.iter_mut().enumerate() {
                *v = 0.1 * f64::from(u32::try_from(i % 5).unwrap_or(0)) - 0.2;
            }
            for v in &mut l.b {
                *v = 0.05;
            }
        }
        let mut losses = vec![0.0; 200];
        train(&mut net, &[0.1, 0.9, 0.8, 0.2, 0.5, 0.5], &[1.0, 0.0, 1.0], 3, 1, 0.3, 200, &mut losses);
        assert!(losses[199] < losses[0] * 0.5);
    }

    #[test]
    fn softmax_sums_to_one_and_survives_a_large_pre_activation() {
        let z = [800.0, 799.0, 1.0];
        let mut out = [0.0; 3];
        softmax_into(&z, &mut out);
        let sum: f64 = out.iter().sum();
        assert!(out.iter().all(|v| v.is_finite()));
        assert!((sum - 1.0).abs() <= 1e-12);
        assert!(out[0] > out[1]);
    }

    #[test]
    fn the_activations_match_the_ring_definitions() {
        assert_eq!(act(Act::Relu, -1.0), 0.0);
        assert_eq!(act(Act::Relu, 2.0), 2.0);
        assert_eq!(act(Act::Sigmoid, 0.0), 0.5);
        assert_eq!(act(Act::Sigmoid, 100.0), 1.0);
        assert_eq!(act(Act::Sigmoid, -100.0), 0.0);
        assert_eq!(act(Act::Tanh, 0.0), 0.0);
        assert_eq!(act(Act::Linear, 7.0), 7.0);
        assert_eq!(act_deriv(Act::Sigmoid, 0.0, 0.5), 0.25);
        assert_eq!(act_deriv(Act::Tanh, 0.0, 0.0), 1.0);
        assert_eq!(act_deriv(Act::Relu, -1.0, 0.0), 0.0);
    }

    #[test]
    fn training_is_deterministic() {
        let mut n1 = make_net(2, &[(3, Act::Tanh), (1, Act::Sigmoid)]);
        for l in &mut n1.layers {
            for (i, v) in l.w.iter_mut().enumerate() {
                *v = 0.13 * f64::from(u32::try_from(i).unwrap_or(0)) - 0.4;
            }
            for v in &mut l.b {
                *v = 0.02;
            }
        }
        let mut n2 = n1.clone();
        let (mut la, mut lb) = (vec![0.0; 50], vec![0.0; 50]);
        train(&mut n1, &[0.1, 0.9, 0.8, 0.2], &[1.0, 0.0], 2, 1, 0.3, 50, &mut la);
        train(&mut n2, &[0.1, 0.9, 0.8, 0.2], &[1.0, 0.0], 2, 1, 0.3, 50, &mut lb);
        assert_eq!(la, lb);
        assert_eq!(n1, n2);
    }

    #[test]
    fn backward_from_delta_is_trains_step_for_a_linear_output() {
        // For a linear output under squared error, train's output delta is out - target, so handing that delta to
        // backward_from_delta after forward_into must move the weights exactly as one epoch of train on one sample.
        let mut a = make_net(2, &[(3, Act::Tanh), (2, Act::Linear)]);
        for l in &mut a.layers {
            for (i, v) in l.w.iter_mut().enumerate() {
                *v = 0.07 * f64::from(u32::try_from(i).unwrap_or(0)) - 0.3;
            }
        }
        let mut b = a.clone();
        let (x, t) = ([0.4, -0.7], [0.25, -0.5]);
        let mut losses = [0.0];
        train(&mut a, &x, &t, 1, 2, 0.1, 1, &mut losses);

        let mut ws = Workspace::init(&b);
        let mut out = [0.0; 2];
        forward_into(&b, &mut ws, &x, &mut out);
        let delta = [out[0] - t[0], out[1] - t[1]];
        backward_from_delta(&mut b, &mut ws, &delta, 0.1);
        assert_eq!(a, b);
    }

    #[test]
    fn softmax_output_trains_with_cross_entropy() {
        let mut net = make_net(2, &[(3, Act::Relu), (2, Act::Softmax)]);
        for l in &mut net.layers {
            for (i, v) in l.w.iter_mut().enumerate() {
                *v = 0.11 * f64::from(u32::try_from(i).unwrap_or(0)) - 0.25;
            }
            for v in &mut l.b {
                *v = 0.1;
            }
        }
        let x = [1.0, 0.0, 0.0, 1.0];
        let y = [1.0, 0.0, 0.0, 1.0];
        let mut losses = vec![0.0; 300];
        train(&mut net, &x, &y, 2, 2, 0.2, 300, &mut losses);
        assert!(losses[299] < losses[0]);
        assert!(losses.iter().all(|v| v.is_finite()));
    }
}
