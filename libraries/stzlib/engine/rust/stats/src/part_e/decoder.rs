//! THE INVERSE TRANSFORM, from the picture back to the data: a network g(y) ~ x trained against a FROZEN embedding,
//! for any embedding (it regresses (position, row) pairs and has no idea what produced the positions). Ported from
//! `decoder.zig` at stzlib 9f08c4dec (the whole file), with its bridge function of ring_bridge_stats.zig,
//! ring_EmbeddingDecoder, as the native `embedding_decoder`. The inverse itself is `ptsne::transform` (the native
//! `ptsne_transform`) with the decoder's network.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! The training is `nn::train`; the network is built, flattened, folded and shaped by ptsne's shared section. BOTH
//! ENDS ARE STANDARDISED AND BOTH ARE FOLDED BACK, so the returned network maps RAW embedding coordinates to RAW data:
//!
//! ```text
//! input  fold:  w' = w/s_y,   b' = b - sum(w * m_y / s_y)
//! output fold:  w'' = w * s_x, b'' = b * s_x + m_x
//! ```
//!
//! Differences from the Zig:
//! * the layers own their weights (see ptsne.rs); the flat list answered is the same numbers in the same order;
//! * an allocation the caller sizes that cannot be made answers OutOfMemory (the bridge then answers 0), rather than
//!   stopping the host;
//! * the native, under the input rule: list items not numbers refused; the hidden widths read as whole numbers of
//!   usize (Zig truncates a fraction, stops the host past the type or on NaN); a network whose size passes a usize, and
//!   n * dims or n * d past a usize, refused (Zig stops the host). NaN and the infinities in y and x are taken as Zig
//!   takes them: standardising and training only sum and multiply them, and the loss answered then reads NaN.

use super::nn;
use super::ptsne::{
    Rng, flat_weights, fold_input, fold_output, item_usize, net_size, product, rows_too_large, shape_of, too_large,
    xavier_net, zero, zeros,
};
use crate::lists::{self, Reply};
use crate::numeric::f64_of;
use std::ffi::c_int;
use stz_seam::RppVal;

/// A trained decoder: its network in ptsne's encoding, and its mean training loss per epoch.
#[derive(Clone, Debug)]
pub struct Decoder {
    pub weights: Vec<f64>,
    pub shape: Vec<f64>,
    /// mean training loss per epoch, so a caller can see it went down
    pub loss: Vec<f64>,
}

/// Train g(y) ~ x against the frozen embedding `y` (n * dims) and the data `x` (n * d). Errors as Zig names them:
/// TooFewPoints, BadShape, OutOfMemory.
#[allow(clippy::too_many_arguments)]
pub fn train_decoder(
    y: &[f64],
    x: &[f64],
    n: usize,
    dims: usize,
    d: usize,
    hidden: &[usize],
    lr: f64,
    epochs: usize,
    seed: u64,
) -> std::result::Result<Decoder, String> {
    if n < 2 || dims == 0 || d == 0 {
        return Err(String::from("TooFewPoints"));
    }
    if hidden.is_empty() {
        return Err(String::from("BadShape"));
    }

    let mut rng = Rng::init(seed);
    let mut net = xavier_net(dims, hidden, d, &mut || rng.uniform())?;

    // standardise both ends
    let mut my = zeros(dims)?;
    let mut sy = zeros(dims)?;
    let mut ys = zeros(product(n, dims, "the embedding's size")?)?;
    standardise(y, n, dims, &mut my, &mut sy, &mut ys);

    let mut mx = zeros(d)?;
    let mut sx = zeros(d)?;
    let mut xs = zeros(product(n, d, "the data's size")?)?;
    standardise(x, n, d, &mut mx, &mut sx, &mut xs);

    let mut loss = zeros(epochs)?;
    nn::train(&mut net, &ys, &xs, n, d, lr, epochs, &mut loss);

    // fold the input scaling into the first layer, and the output scaling into the last
    fold_input(&mut net, &my, &sy);
    fold_output(&mut net, &mx, &sx);

    let shape = shape_of(&net);
    Ok(Decoder { weights: flat_weights(&net)?, shape, loss })
}

/// Each of the `w` columns of `v` (n rows) to mean 0 and spread 1 into `out`, its mean and spread kept; a spread
/// below 1e-12 (a constant column) is taken as 1.
fn standardise(v: &[f64], n: usize, w: usize, mean: &mut [f64], sdev: &mut [f64], out: &mut [f64]) {
    for t in 0..w {
        let mut m = 0.0;
        for i in 0..n {
            m += v[i * w + t];
        }
        m /= f64_of(n);
        let mut q = 0.0;
        for i in 0..n {
            let z = v[i * w + t] - m;
            q += z * z;
        }
        let sd = (q / f64_of(n)).sqrt();
        mean[t] = m;
        sdev[t] = if sd > 1e-12 { sd } else { 1.0 };
        for i in 0..n {
            out[i * w + t] = (v[i * w + t] - m) / sdev[t];
        }
    }
}

// ---- the native ---------------------------------------------------------------------------------------------------

/// embeddingdecoder(list y, list x, n, dims, d, list hidden, rate, epochs, seed u64)
/// -> [shapeLen, weightLen, lossLen, shape..., weights..., loss...]; 0 where the Zig bridge answers 0.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn embedding_decoder(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineembeddingdecoder", args, argc, out, |a, vals| {
            a.expect(9)?;
            let Some(y) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let Some(x) = lists::numbers(a, vals, 2)? else {
                return Ok(zero());
            };
            let n = a.usize(3)?;
            let dims = a.usize(4)?;
            let d = a.usize(5)?;
            let Some(hv) = lists::numbers(a, vals, 6)? else {
                return Ok(zero());
            };
            let lr = a.f64(7)?;
            let epochs = a.usize(8)?;
            let seed = a.u64(9)?;

            if n < 2 || dims == 0 || d == 0 || hv.is_empty() || epochs == 0 {
                return Ok(zero());
            }
            let Some(ndims) = n.checked_mul(dims) else {
                return Err(rows_too_large(a, "the embedding's size", n, dims));
            };
            if y.len() != ndims {
                return Ok(zero());
            }
            let Some(nd) = n.checked_mul(d) else {
                return Err(rows_too_large(a, "the data's size", n, d));
            };
            if x.len() != nd {
                return Ok(zero());
            }

            let mut hidden = Vec::with_capacity(hv.len());
            for &v in &hv {
                hidden.push(item_usize(a, 6, v)?);
            }
            if net_size(dims, &hidden, d).is_none() {
                return Err(too_large(a));
            }

            let rate = if lr <= 0.0 { 0.02 } else { lr };
            let Ok(dec) = train_decoder(&y, &x, n, dims, d, &hidden, rate, epochs, seed) else {
                return Ok(zero());
            };
            let mut v = Vec::new();
            v.push(f64_of(dec.shape.len()));
            v.push(f64_of(dec.weights.len()));
            v.push(f64_of(dec.loss.len()));
            v.extend_from_slice(&dec.shape);
            v.extend_from_slice(&dec.weights);
            v.extend_from_slice(&dec.loss);
            Ok(Reply::numbers(v))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::ptsne;
    use super::*;

    /// n points along a curve in 3 dimensions, and a 2-dimensional picture of them that keeps their order
    fn curve(n: usize) -> (Vec<f64>, Vec<f64>) {
        let mut x = Vec::new();
        let mut y = Vec::new();
        for i in 0..n {
            let t = f64_of(i) / f64_of(n - 1);
            x.extend_from_slice(&[10.0 * t, 5.0 + 3.0 * t * t, -2.0 * t]);
            y.extend_from_slice(&[400.0 * t - 200.0, 50.0 * (t - 0.5) * (t - 0.5)]);
        }
        (y, x)
    }

    #[test]
    fn the_network_and_its_trace_have_zigs_shape() {
        let (y, x) = curve(20);
        let dec = train_decoder(&y, &x, 20, 2, 3, &[8, 6], 0.02, 50, 7).unwrap();
        // [dims, layers, 8 tanh, 6 tanh, 3 linear]
        assert_eq!(dec.shape, vec![2.0, 3.0, 8.0, 2.0, 6.0, 2.0, 3.0, 3.0]);
        assert_eq!(dec.weights.len(), 8 * 2 + 8 + 6 * 8 + 6 + 3 * 6 + 3);
        assert_eq!(Some(dec.weights.len()), net_size(2, &[8, 6], 3));
        assert_eq!(dec.loss.len(), 50);
        assert!(dec.loss.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn the_loss_goes_down_and_the_inverse_finds_the_rows() {
        let n = 24;
        let (y, x) = curve(n);
        let dec = train_decoder(&y, &x, n, 2, 3, &[16], 0.02, 400, 42).unwrap();
        assert!(dec.loss[399] < dec.loss[0] * 0.2);
        // the folded network takes RAW embedding coordinates and answers RAW rows
        let mut back = vec![0.0; n * 3];
        assert_eq!(ptsne::transform(&dec.shape, &dec.weights, &y, n, &mut back), Ok(3));
        let mut worst: f64 = 0.0;
        for (b, t) in back.iter().zip(x.iter()) {
            worst = worst.max((b - t).abs());
        }
        // the data spans 10 units; the inverse lands within a tenth of that
        assert!(worst < 1.0, "worst {worst}");
    }

    #[test]
    fn the_same_seed_gives_the_same_decoder() {
        let (y, x) = curve(10);
        let a = train_decoder(&y, &x, 10, 2, 3, &[5], 0.02, 30, 3).unwrap();
        let b = train_decoder(&y, &x, 10, 2, 3, &[5], 0.02, 30, 3).unwrap();
        assert_eq!(a.weights, b.weights);
        assert_eq!(a.loss, b.loss);
    }

    #[test]
    fn a_constant_column_is_taken_with_spread_one() {
        let mut m = [0.0; 3];
        let mut s = [0.0; 3];
        let mut out = [0.0; 6];
        standardise(&[1.0, 5.0, 2.0, 3.0, 5.0, 4.0], 2, 3, &mut m, &mut s, &mut out);
        assert_eq!(m, [2.0, 5.0, 3.0]);
        assert_eq!(s, [1.0, 1.0, 1.0]);
        assert_eq!(out, [-1.0, 0.0, -1.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn what_it_refuses() {
        let (y, x) = curve(4);
        assert_eq!(train_decoder(&y, &x, 1, 2, 3, &[4], 0.02, 5, 1).err().as_deref(), Some("TooFewPoints"));
        assert_eq!(train_decoder(&y, &x, 4, 0, 3, &[4], 0.02, 5, 1).err().as_deref(), Some("TooFewPoints"));
        assert_eq!(train_decoder(&y, &x, 4, 2, 0, &[4], 0.02, 5, 1).err().as_deref(), Some("TooFewPoints"));
        assert_eq!(train_decoder(&y, &x, 4, 2, 3, &[], 0.02, 5, 1).err().as_deref(), Some("BadShape"));
    }
}
