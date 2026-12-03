//! Distances and similarities between two vectors of numbers: cosine, Euclidean, Manhattan, the dot product, and a
//! vector's magnitude. Ported from `engine/src/similarity.zig` and `ring_bridge_similarity.zig` at stzlib 9f08c4dec.
//!
//! The arithmetic is Zig's, in Zig's order: the whole chunks of eight elements are summed in eight lanes (lane j takes
//! elements j, j+8, j+16, ...), the lanes are added one after another, lane 0 first, as `@reduce(.Add)` adds them in
//! Zig's strict float mode, and the elements past the last whole chunk are added after that, one by one. So a sum is
//! the same double in both libraries, not only a close one.
//!
//! As in the Zig bridge: an empty vector, and two vectors of different lengths, answer 0; the magnitude of a vector
//! is its Euclidean distance from the zero vector of its length; the three-element forms take six numbers.
//!
//! Not carried: `stz_sim_euclidean_sq`, `stz_sim_jaccard_sorted` and `stz_sim_normalize`, which no registered name
//! reaches, and the C exports.

const LANES: usize = 8;

/// The eight lanes added one after another, lane 0 first.
fn reduce(v: &[f64; LANES]) -> f64 {
    let mut s = v[0];
    for x in &v[1..] {
        s += x;
    }
    s
}

/// What the bridge answers for two vectors: 0 when either is empty or their lengths differ, the metric otherwise.
pub fn pair_metric(a: &[f64], b: &[f64], f: fn(&[f64], &[f64]) -> f64) -> f64 {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    f(a, b)
}

/// The cosine of the angle between a and b (equal lengths): their dot product over the product of their
/// magnitudes, 0 when either magnitude is 0.
pub fn cosine(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut vdot = [0.0f64; LANES];
    let mut vma = [0.0f64; LANES];
    let mut vmb = [0.0f64; LANES];
    let mut i = 0;
    while i + LANES <= n {
        for j in 0..LANES {
            let (x, y) = (a[i + j], b[i + j]);
            vdot[j] += x * y;
            vma[j] += x * x;
            vmb[j] += y * y;
        }
        i += LANES;
    }
    let mut dot = reduce(&vdot);
    let mut mag_a = reduce(&vma);
    let mut mag_b = reduce(&vmb);
    while i < n {
        dot += a[i] * b[i];
        mag_a += a[i] * a[i];
        mag_b += b[i] * b[i];
        i += 1;
    }
    let denom = mag_a.sqrt() * mag_b.sqrt();
    if denom == 0.0 {
        return 0.0;
    }
    dot / denom
}

/// The Euclidean distance between a and b (equal lengths).
pub fn euclidean(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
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
    sum.sqrt()
}

/// The Manhattan distance between a and b (equal lengths): the sum of the absolute differences.
pub fn manhattan(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut acc = [0.0f64; LANES];
    let mut i = 0;
    while i + LANES <= n {
        for j in 0..LANES {
            acc[j] += (a[i + j] - b[i + j]).abs();
        }
        i += LANES;
    }
    let mut sum = reduce(&acc);
    while i < n {
        sum += (a[i] - b[i]).abs();
        i += 1;
    }
    sum
}

/// The dot product of a and b (equal lengths).
pub fn dot_product(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut acc = [0.0f64; LANES];
    let mut i = 0;
    while i + LANES <= n {
        for j in 0..LANES {
            acc[j] += a[i + j] * b[i + j];
        }
        i += LANES;
    }
    let mut dot = reduce(&acc);
    while i < n {
        dot += a[i] * b[i];
        i += 1;
    }
    dot
}

/// A vector's magnitude, as the bridge computes it: its Euclidean distance from the zero vector of its length; 0 for
/// an empty vector.
pub fn magnitude(a: &[f64]) -> f64 {
    if a.is_empty() {
        return 0.0;
    }
    let zero = vec![0.0f64; a.len()];
    euclidean(a, &zero)
}

pub fn cosine3(a1: f64, a2: f64, a3: f64, b1: f64, b2: f64, b3: f64) -> f64 {
    cosine(&[a1, a2, a3], &[b1, b2, b3])
}

pub fn euclidean3(a1: f64, a2: f64, a3: f64, b1: f64, b2: f64, b3: f64) -> f64 {
    euclidean(&[a1, a2, a3], &[b1, b2, b3])
}

pub fn manhattan3(a1: f64, a2: f64, a3: f64, b1: f64, b2: f64, b3: f64) -> f64 {
    manhattan(&[a1, a2, a3], &[b1, b2, b3])
}

pub fn dot_product3(a1: f64, a2: f64, a3: f64, b1: f64, b2: f64, b3: f64) -> f64 {
    dot_product(&[a1, a2, a3], &[b1, b2, b3])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_the_exact_values_the_guard_asks() {
        assert_eq!(cosine(&[1.0, 1.0, 1.0, 1.0], &[1.0, 1.0, 1.0, -1.0]), 0.5);
        assert_eq!(euclidean(&[0.0, 0.0], &[3.0, 4.0]), 5.0);
        assert_eq!(manhattan(&[1.0, 2.0, 3.0], &[4.0, 6.0, 3.0]), 7.0);
        assert_eq!(dot_product(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0]), 32.0);
        assert_eq!(magnitude(&[3.0, 4.0]), 5.0);
        let ones = vec![1.0; 1600];
        assert_eq!(cosine(&ones, &ones), 1.0);
        assert_eq!(magnitude(&ones), 40.0);
        assert_eq!(pair_metric(&[1.0], &[1.0, 2.0], cosine), 0.0);
    }

    #[test]
    fn the_lanes_and_the_remainder_add_in_zig_order() {
        // 0.1 + 0.2 + 0.3 differs by grouping; 9 elements put one in the remainder
        let a: Vec<f64> = (1..=9).map(|k| f64::from(k) * 0.1).collect();
        let ones = vec![1.0; 9];
        let lanes = (0.1 + 0.2 + 0.30000000000000004 + 0.4 + 0.5 + 0.6000000000000001 + 0.7000000000000001 + 0.8) + 0.9;
        assert_eq!(dot_product(&a, &ones), lanes);
    }
}
