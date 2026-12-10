//! The vector arithmetic part (e) of the stats group calls, ported from `engine/src/similarity.zig` at stzlib 9f08c4dec:
//! `stz_sim_euclidean` (cluster.zig's distance), `stz_sim_euclidean_sq` (density.zig's), `stz_sim_dot_product`
//! (ann.zig's and lbfgs.zig's) and `stz_sim_normalize` (ann.zig's).
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! The arithmetic is Zig's, in Zig's order, so a sum is the same double and not only a close one: the whole chunks of
//! eight elements are summed in eight lanes (lane j takes elements j, j+8, j+16, ...), the lanes are then added one
//! after another, lane 0 first (`@reduce(.Add)` in Zig's strict float mode is an ordered reduction), and the elements
//! past the last whole chunk are added after that, one by one. The dot product is `numeric::dot_lanes`, the crate's one
//! copy of it (part (a)'s numbuf and part (e)'s lbfgs and ann reach it through here or directly); the squared distance
//! and the normalising, whose lanes square a difference or an element, are written here, checked against
//! similarity.zig line by line. This module does not depend on the similarity crate.
//!
//! The signatures keep the Zig's: two vectors and their length `dim` (an i32, as the C ABI has it); the first `dim`
//! elements of each are read, and a `dim` of 0 or below answers 0 (the normalising leaves the vector alone).
//!
//! Differences from the Zig:
//! * a vector shorter than `dim` panics, which the seam turns into a refusal, where the Zig reads past its end;
//! * not carried: the cosine, the Manhattan distance and the sorted Jaccard, which part (e) does not call, and the C
//!   exports.

use crate::numeric;

const LANES: usize = 8;

/// The eight lanes added one after another, lane 0 first: Zig's `@reduce(.Add)` on a `@Vector(8, f64)`.
fn reduce(v: &[f64; LANES]) -> f64 {
    let mut s = v[0];
    for x in &v[1..] {
        s += x;
    }
    s
}

/// The count of elements a call reads: None for a `dim` of 0 or below, which every function answers early.
fn count(dim: i32) -> Option<usize> {
    if dim <= 0 {
        return None;
    }
    usize::try_from(dim).ok()
}

/// The Euclidean distance between the first `dim` elements of a and b: the square root of `stz_sim_euclidean_sq`,
/// whose sum is the same, operation for operation, as the one similarity.zig writes out again in this function.
pub fn stz_sim_euclidean(a: &[f64], b: &[f64], dim: i32) -> f64 {
    if count(dim).is_none() {
        return 0.0;
    }
    stz_sim_euclidean_sq(a, b, dim).sqrt()
}

/// The squared Euclidean distance between the first `dim` elements of a and b: the same sum, without the root.
pub fn stz_sim_euclidean_sq(a: &[f64], b: &[f64], dim: i32) -> f64 {
    let Some(n) = count(dim) else {
        return 0.0;
    };
    let (a, b) = (&a[..n], &b[..n]);
    let mut acc = [0.0f64; LANES];
    let mut i = 0;
    while i + LANES <= n {
        for j in 0..LANES {
            let d = a[i + j] - b[i + j];
            acc[j] += d * d;
        }
        i += LANES;
    }
    let mut sum = reduce(&acc);
    while i < n {
        let d = a[i] - b[i];
        sum += d * d;
        i += 1;
    }
    sum
}

/// The dot product of the first `dim` elements of a and b: the crate's one port of this function's lanes,
/// `numeric::dot_lanes` (which numbuf's dot, part (a), calls too), over exactly `dim` elements.
pub fn stz_sim_dot_product(a: &[f64], b: &[f64], dim: i32) -> f64 {
    let Some(n) = count(dim) else {
        return 0.0;
    };
    numeric::dot_lanes(&a[..n], &b[..n])
}

/// Scales the first `dim` elements of `v` to unit length, in place. A zero vector is left alone rather than filled
/// with NaN. The magnitude is summed in lanes like the dot product; each element is then divided by it once (the Zig
/// divides the whole chunks lane by lane and the rest one by one, which is the same division per element).
pub fn stz_sim_normalize(v: &mut [f64], dim: i32) {
    let Some(n) = count(dim) else {
        return;
    };
    let v = &mut v[..n];
    let mut acc = [0.0f64; LANES];
    let mut i = 0;
    while i + LANES <= n {
        for j in 0..LANES {
            let x = v[i + j];
            acc[j] += x * x;
        }
        i += LANES;
    }
    let mut mag = reduce(&acc);
    while i < n {
        mag += v[i] * v[i];
        i += 1;
    }
    mag = mag.sqrt();
    if mag == 0.0 {
        return;
    }
    for x in v.iter_mut() {
        *x /= mag;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    fn rel_close(expected: f64, got: f64, tol: f64) -> bool {
        (expected - got).abs() <= tol * expected.abs().max(got.abs())
    }

    #[test]
    fn the_zig_test_values() {
        assert!(close(stz_sim_euclidean(&[0.0, 0.0], &[3.0, 4.0], 2), 5.0, 0.001));
        assert!(close(stz_sim_dot_product(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0], 3), 32.0, 0.001));
        let mut v = [3.0, 4.0];
        stz_sim_normalize(&mut v, 2);
        assert!(close(v[0], 0.6, 0.001));
        assert!(close(v[1], 0.8, 0.001));
        // a non-positive length answers 0
        let z = [1.0, 2.0, 3.0];
        assert_eq!(stz_sim_euclidean(&z, &z, 0), 0.0);
        assert_eq!(stz_sim_euclidean_sq(&z, &[0.0; 3], -1), 0.0);
        assert_eq!(stz_sim_dot_product(&z, &z, 0), 0.0);
    }

    #[test]
    fn no_cap_at_any_dimension() {
        for dim in [384usize, 768, 1024, 1025, 1536, 4096] {
            let a: Vec<f64> = (0..dim).map(|i| f64::from(u32::try_from(i % 17).unwrap_or(0)) + 1.0).collect();
            let d = i32::try_from(dim).unwrap_or(0);
            assert!(close(stz_sim_euclidean(&a, &a, d), 0.0, 1e-12));
            assert!(stz_sim_dot_product(&a, &a, d) > 0.0);
        }
    }

    #[test]
    fn the_lanes_agree_with_plain_scalar_loops() {
        let a: Vec<f64> = (0..40).map(|i| f64::from(i) * 0.5 - 3.0).collect();
        let b: Vec<f64> = (0..40).map(|i| 7.0 - f64::from(i) * 0.25).collect();
        for n in 1..=40usize {
            let dim = i32::try_from(n).unwrap_or(0);
            let mut dot = 0.0;
            let mut euc = 0.0;
            for k in 0..n {
                dot += a[k] * b[k];
                euc += (a[k] - b[k]) * (a[k] - b[k]);
            }
            assert!(rel_close(dot, stz_sim_dot_product(&a, &b, dim), 1e-13));
            assert!(rel_close(euc.sqrt(), stz_sim_euclidean(&a, &b, dim), 1e-13));
            assert!(rel_close(euc, stz_sim_euclidean_sq(&a, &b, dim), 1e-13));
            let mut v = a.clone();
            stz_sim_normalize(&mut v, dim);
            let m2: f64 = v[..n].iter().map(|x| x * x).sum();
            assert!(close(m2.sqrt(), 1.0, 1e-12));
        }
        let mut zeros = [0.0; 10];
        stz_sim_normalize(&mut zeros, 10);
        assert!(zeros.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn the_lanes_and_the_remainder_add_in_zig_order() {
        // 0.1 + 0.2 + 0.3 differs by grouping; nine elements put one in the remainder
        let a: Vec<f64> = (1..=9).map(|k| f64::from(k) * 0.1).collect();
        let ones = vec![1.0; 9];
        let lanes = (0.1 + 0.2 + 0.30000000000000004 + 0.4 + 0.5 + 0.6000000000000001 + 0.7000000000000001 + 0.8) + 0.9;
        assert_eq!(stz_sim_dot_product(&a, &ones, 9), lanes);
        // the squared distance from the zero vector is the same sum of squares
        let sq: Vec<f64> = a.iter().map(|x| x * x).collect();
        let zero = vec![0.0; 9];
        let lanes_sq = (sq[0] + sq[1] + sq[2] + sq[3] + sq[4] + sq[5] + sq[6] + sq[7]) + sq[8];
        assert_eq!(stz_sim_euclidean_sq(&a, &zero, 9), lanes_sq);
        assert_eq!(stz_sim_euclidean(&a, &zero, 9), lanes_sq.sqrt());
    }

    #[test]
    fn symmetric_and_longer_slices_read_only_dim() {
        let a: Vec<f64> = (1..=12).map(f64::from).collect();
        let b: Vec<f64> = (1..=12).rev().map(f64::from).collect();
        assert_eq!(stz_sim_euclidean(&a, &b, 12), stz_sim_euclidean(&b, &a, 12));
        // a caller hands the rest of a flat buffer, as density.zig does: only dim elements are read
        assert_eq!(stz_sim_euclidean_sq(&a, &b[..], 3), stz_sim_euclidean_sq(&a[..3], &b[..3], 3));
    }
}
