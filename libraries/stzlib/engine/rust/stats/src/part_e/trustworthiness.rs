//! The embedding witness, trustworthiness (Venna & Kaski 2006), as scikit-learn computes it: `trustworthiness.zig` at
//! stzlib 9f08c4dec, before its first test (line 120) -- the exact CPU witness and the route that asks the device
//! first (umap_gpu.zig's `trustworthiness`, here `super::umap_gpu::trustworthiness`); with the native
//! embeddingtrustworthiness from `ring_bridge_stats.zig`.
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! ```text
//! T(k) = 1 - 2 / (n k (2n - 3k - 1)) * sum_i sum_{j in U_i^k} (r(i, j) - k)
//! ```
//!
//! U_i^k = the points among the k nearest of i IN THE EMBEDDING that are NOT among its k nearest in the INPUT; r(i, j)
//! = the rank of j in i's input ordering (1 = nearest, i itself excluded). Ties go to the lower index, the k-NN
//! kernel's rule, on both routes.
//!
//! Function for function, in Zig's order of operations; `cpu` and `run` answer `Err("BadShape")` where the Zig answers
//! its BadShape error (the allocator argument dropped). The device route keeps its gate (1024 points unless forced):
//! under it the CPU answers without opening a device.
//!
//! Differences from the Zig:
//! * a list item that is not a number is refused (Zig reads it as 0), and a value that is not finite in x or y is
//!   refused: the witness ranks distances, an order, and a NaN distance has no place in it (an infinity makes one,
//!   inf - inf);
//! * n, d, dims and k are whole numbers of a usize (a fraction, NaN, an infinity or a negative number is refused, where
//!   Zig truncates or stops the host); the mode is clamped to 0..2 as the bridge clamps it (NaN reads 0, as Zig's
//!   @max answers its other operand) and a fraction left after the clamp is refused (Zig truncates it);
//! * n * d or n * dims past a usize is the length of no list, and answers 0 as any shape that does not hold (Zig's
//!   multiplication stops the host); inside `cpu`, the same product past a usize is BadShape.

use super::umap_gpu;
use crate::lists::{self, Reply};
use crate::numeric::f64_of;
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal};

/// The text of trustworthiness.zig's BadShape error.
const BAD_SHAPE: &str = "BadShape";

fn dist2(a: &[f64], b: &[f64]) -> f64 {
    let mut s = 0.0;
    for (p, q) in a.iter().zip(b) {
        let df = p - q;
        s += df * df;
    }
    s
}

/// Is l closer to i than j is, under the k-NN kernel's tie rule (equal distance: the lower index is nearer)?
fn nearer(dl: f64, l: usize, dj: f64, j: usize) -> bool {
    dl < dj || (dl == dj && l < j)
}

/// The k nearest of point i by the row of squared distances `drow` (i itself excluded), with the kernel's tie rule;
/// writes k indices, nearest first.
fn select_k(drow: &[f64], i: usize, k: usize, out: &mut [usize]) {
    let mut have: usize = 0;
    for (j, &dj) in drow.iter().enumerate() {
        if j == i {
            continue;
        }
        // insertion into a sorted k-array: walk left while the neighbour is strictly farther (or equal with a higher
        // index)
        if have < k || nearer(dj, j, drow[out[have - 1]], out[have - 1]) {
            let mut pos = have;
            while pos > 0 && nearer(dj, j, drow[out[pos - 1]], out[pos - 1]) {
                pos -= 1;
            }
            if have < k {
                have += 1;
            }
            let mut m = have - 1;
            while m > pos {
                out[m] = out[m - 1];
                m -= 1;
            }
            out[pos] = j;
        }
    }
}

/// trustworthiness.zig's `cpu`: the exact witness. x is n x d row-major, y is n x dims row-major. `Err("BadShape")`
/// for a shape outside the definition: n below 2, d, dims or k 0, k not below n, a list shorter than its shape, or
/// 2n < 3k + 1 (the normaliser's domain, sklearn's too).
pub fn cpu(x: &[f64], n: usize, d: usize, y: &[f64], dims: usize, k: usize) -> Result<f64, String> {
    let short = |len: usize, a: usize, b: usize| a.checked_mul(b).is_none_or(|ab| len < ab);
    if n < 2 || d == 0 || dims == 0 || k == 0 || k >= n || short(x.len(), n, d) || short(y.len(), n, dims) {
        return Err(String::from(BAD_SHAPE));
    }
    // k < n here, and n is at most a list's length, so neither side overflows
    if 2 * n < 3 * k + 1 {
        return Err(String::from(BAD_SHAPE));
    }
    let mut din = vec![0.0; n];
    let mut dem = vec![0.0; n];
    let mut kin = vec![0usize; k];
    let mut kem = vec![0usize; k];
    let mut penalty = 0.0;
    for i in 0..n {
        let xi = &x[i * d..i * d + d];
        let yi = &y[i * dims..i * dims + dims];
        for l in 0..n {
            din[l] = dist2(xi, &x[l * d..l * d + d]);
            dem[l] = dist2(yi, &y[l * dims..l * dims + dims]);
        }
        select_k(&din, i, k, &mut kin);
        select_k(&dem, i, k, &mut kem);
        for &j in &kem {
            let mut member = false;
            for &q in &kin {
                if q == j {
                    member = true;
                }
            }
            if member {
                continue;
            }
            // the rank of j in i's input ordering: one more than the count of points nearer than j
            let mut count: usize = 0;
            for l in 0..n {
                if l == i || l == j {
                    continue;
                }
                if nearer(din[l], l, din[j], j) {
                    count += 1;
                }
            }
            let rank = count + 1;
            penalty += f64_of(rank) - f64_of(k);
        }
    }
    let nf = f64_of(n);
    let kf = f64_of(k);
    Ok(1.0 - 2.0 / (nf * kf * (2.0 * nf - 3.0 * kf - 1.0)) * penalty)
}

/// trustworthiness.zig's `run`: the witness by whichever route serves. mode 0 = the engine decides (the device past
/// its gate), 1 = the CPU, 2 = the device whatever the gate; the CPU answers whenever the device does not.
pub fn run(x: &[f64], n: usize, d: usize, y: &[f64], dims: usize, k: usize, mode: u8) -> Result<f64, String> {
    if mode != 1
        && let Some(t) = umap_gpu::trustworthiness(x, n, d, y, dims, k, mode == 2)
    {
        return Ok(t);
    }
    cpu(x, n, d, y, dims, k)
}

// ---- the native ----------------------------------------------------------------------------------------------------

/// Refuses a value that is not finite in data list argument `k` (see the header for why).
fn finite_data(a: &Args, k: usize, v: &[f64]) -> Result<(), Refusal> {
    match v.iter().find(|x| !x.is_finite()) {
        Some(bad) => Err(a.refuse(format!("argument {k} holds {bad}, and a finite number is wanted"))),
        None => Ok(()),
    }
}

/// embeddingtrustworthiness(list x, n, d, list y, dims, k, mode) -> T, at most 1 (mode clamped to 0..2: 0 the engine
/// decides the route, 1 the CPU, 2 the device past its gate); 0 for an empty or ragged list, a shape that does not
/// hold, or one outside the definition.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn embedding_trustworthiness(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineembeddingtrustworthiness", args, argc, out, |a, vals| {
            let zero = || Reply::Value(Answer::Int(0));
            a.expect(7)?;
            let Some(x) = lists::numbers(a, vals, 1)? else {
                return Ok(zero());
            };
            let n = a.usize(2)?;
            let d = a.usize(3)?;
            let Some(y) = lists::numbers(a, vals, 4)? else {
                return Ok(zero());
            };
            let dims = a.usize(5)?;
            let k = a.usize(6)?;
            // the bridge's @intFromFloat(@min(@max(mode, 0), 2)): NaN reads 0, then the clamp, then a whole number
            let given = a.f64(7)?;
            let clamped = given.max(0.0).min(2.0);
            let mode: u8 = if clamped == 0.0 {
                0
            } else if clamped == 1.0 {
                1
            } else if clamped == 2.0 {
                2
            } else {
                return Err(a.refuse(format!("argument 7, the mode, is {given}, which is no whole number")));
            };
            if n.checked_mul(d) != Some(x.len()) || n.checked_mul(dims) != Some(y.len()) {
                return Ok(zero());
            }
            finite_data(a, 1, &x)?;
            finite_data(a, 4, &y)?;
            Ok(match run(&x, n, d, &y, dims, k, mode) {
                Ok(t) => Reply::Value(Answer::Num(t)),
                Err(_) => zero(),
            })
        })
    }
}

// ---- tests ---------------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_points_on_a_line_one_folded_back_score_0_4() {
        // input 0 1 2 3 10; embedding 0 1 2 3 0.5 -- point 4 lands next to 0 and 1; penalty 9, normaliser 1/15
        let x = [0.0, 1.0, 2.0, 3.0, 10.0];
        let y = [0.0, 1.0, 2.0, 3.0, 0.5];
        let t = cpu(&x, 5, 1, &y, 1, 1).unwrap();
        assert!((t - 0.4).abs() <= 1e-12, "{t}");
    }

    #[test]
    fn an_embedding_that_keeps_every_neighbour_scores_exactly_1() {
        let x = [0.0, 0.0, 1.0, 0.0, 2.0, 0.0, 3.0, 0.0, 10.0, 0.0, 11.0, 0.0];
        let y = [0.0, 1.0, 2.0, 3.0, 10.0, 11.0];
        assert_eq!(cpu(&x, 6, 2, &y, 1, 2).unwrap(), 1.0);
    }

    #[test]
    fn shapes_outside_the_definition_are_refused() {
        let x = [0.0, 1.0, 2.0, 3.0];
        let y = [0.0, 1.0, 2.0, 3.0];
        assert_eq!(cpu(&x, 4, 1, &y, 1, 4).unwrap_err(), BAD_SHAPE); // k >= n
        assert_eq!(cpu(&x, 4, 1, &y, 1, 3).unwrap_err(), BAD_SHAPE); // 2n < 3k + 1
        assert_eq!(cpu(&x, 5, 1, &y, 1, 1).unwrap_err(), BAD_SHAPE); // a list shorter than its shape
        assert_eq!(cpu(&x, usize::MAX, 2, &y, 1, 1).unwrap_err(), BAD_SHAPE); // n * d past a usize
    }

    #[test]
    fn the_cpu_route_answers_mode_1_and_mode_0_under_the_gate() {
        let x = [0.0, 1.0, 2.0, 3.0, 10.0];
        let y = [0.0, 1.0, 2.0, 3.0, 0.5];
        assert_eq!(run(&x, 5, 1, &y, 1, 1, 1).unwrap(), cpu(&x, 5, 1, &y, 1, 1).unwrap());
        assert_eq!(run(&x, 5, 1, &y, 1, 1, 0).unwrap(), cpu(&x, 5, 1, &y, 1, 1).unwrap());
    }

    #[test]
    fn select_k_breaks_ties_to_the_lower_index() {
        // distances from point 2: 4 1 0 1 4 -- the nearest two are 1 and 3, in that order (equal, lower index first)
        let drow = [4.0, 1.0, 0.0, 1.0, 4.0];
        let mut out = [0usize; 3];
        select_k(&drow, 2, 3, &mut out);
        assert_eq!(out, [1, 3, 0]);
    }
}
