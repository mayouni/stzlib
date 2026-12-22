//! The four lane loops of the stats group, each written twice (RUST-STATSWIDE-01): plainly, for the baseline every
//! library loads at (x86-64-v2), and with AVX, taken when the processor reports it at run time -- as the shared Zig,
//! built for the machine's own processor, runs them. `sha256` picks its SHA instructions the same way.
//!
//! Each reads the whole chunks of eight elements and answers its lanes; the caller adds them in order and then the
//! tail. The two copies do the same operations in the same order on each lane, and neither fuses a multiply with an
//! add, so they give the same bits: the test below asks that of every length around the lanes.

/// stats.zig's and similarity.zig's lane count.
pub const LANES: usize = 8;

/// The elements in the whole chunks of `n`.
pub fn whole(n: usize) -> usize {
    n / LANES * LANES
}

/// The lanes of the sum of a * b, over the shorter of the two.
pub fn dot(a: &[f64], b: &[f64]) -> [f64; LANES] {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx") {
        // SAFETY: the processor reported AVX.
        return unsafe { avx::dot(a, b) };
    }
    plain::dot(a, b)
}

/// The lanes of the sum of (a - b) squared, over the shorter of the two.
pub fn sq_diff(a: &[f64], b: &[f64]) -> [f64; LANES] {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx") {
        // SAFETY: the processor reported AVX.
        return unsafe { avx::sq_diff(a, b) };
    }
    plain::sq_diff(a, b)
}

/// The lanes of the sum of (x - mean) squared.
pub fn sq_from(data: &[f64], mean: f64) -> [f64; LANES] {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx") {
        // SAFETY: the processor reported AVX.
        return unsafe { avx::sq_from(data, mean) };
    }
    plain::sq_from(data, mean)
}

/// The lanes of the compensated (Neumaier) sum: the totals, and what each lost.
pub fn neumaier(data: &[f64]) -> ([f64; LANES], [f64; LANES]) {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx") {
        // SAFETY: the processor reported AVX.
        return unsafe { avx::neumaier(data) };
    }
    plain::neumaier(data)
}

mod plain {
    use super::LANES;

    pub fn dot(a: &[f64], b: &[f64]) -> [f64; LANES] {
        let mut acc = [0.0f64; LANES];
        for (x, y) in a.chunks_exact(LANES).zip(b.chunks_exact(LANES)) {
            for k in 0..LANES {
                acc[k] += x[k] * y[k];
            }
        }
        acc
    }

    pub fn sq_diff(a: &[f64], b: &[f64]) -> [f64; LANES] {
        let mut acc = [0.0f64; LANES];
        for (x, y) in a.chunks_exact(LANES).zip(b.chunks_exact(LANES)) {
            for k in 0..LANES {
                let d = x[k] - y[k];
                acc[k] += d * d;
            }
        }
        acc
    }

    pub fn sq_from(data: &[f64], mean: f64) -> [f64; LANES] {
        let mut acc = [0.0f64; LANES];
        for x in data.chunks_exact(LANES) {
            for k in 0..LANES {
                let d = x[k] - mean;
                acc[k] += d * d;
            }
        }
        acc
    }

    pub fn neumaier(data: &[f64]) -> ([f64; LANES], [f64; LANES]) {
        let mut total = [0.0f64; LANES];
        let mut c = [0.0f64; LANES];
        for v in data.chunks_exact(LANES) {
            for k in 0..LANES {
                let x = v[k];
                let t = total[k] + x;
                c[k] += if total[k].abs() >= x.abs() { (total[k] - t) + x } else { (x - t) + total[k] };
                total[k] = t;
            }
        }
        (total, c)
    }
}

#[cfg(target_arch = "x86_64")]
mod avx {
    use super::{LANES, whole};
    use std::arch::x86_64::{
        __m256d, _CMP_GE_OQ, _mm256_add_pd, _mm256_andnot_pd, _mm256_blendv_pd, _mm256_cmp_pd, _mm256_loadu_pd,
        _mm256_mul_pd, _mm256_set1_pd, _mm256_setzero_pd, _mm256_storeu_pd, _mm256_sub_pd,
    };

    /// Four elements of `v` from `i`.
    #[inline]
    #[target_feature(enable = "avx")]
    fn four(v: &[f64], i: usize) -> __m256d {
        let four = &v[i..i + 4];
        // SAFETY: `four` is four doubles; the load asks no alignment.
        unsafe { _mm256_loadu_pd(four.as_ptr()) }
    }

    #[target_feature(enable = "avx")]
    fn out(v: [__m256d; 2]) -> [f64; LANES] {
        let mut o = [0.0f64; LANES];
        // SAFETY: `o` is eight doubles, two stores of four; a store asks no alignment.
        unsafe {
            _mm256_storeu_pd(o.as_mut_ptr(), v[0]);
            _mm256_storeu_pd(o.as_mut_ptr().add(4), v[1]);
        }
        o
    }

    #[target_feature(enable = "avx")]
    pub fn dot(a: &[f64], b: &[f64]) -> [f64; LANES] {
        let n = whole(a.len().min(b.len()));
        let (a, b) = (&a[..n], &b[..n]);
        let mut acc = [_mm256_setzero_pd(); 2];
        for i in (0..n).step_by(LANES) {
            acc[0] = _mm256_add_pd(acc[0], _mm256_mul_pd(four(a, i), four(b, i)));
            acc[1] = _mm256_add_pd(acc[1], _mm256_mul_pd(four(a, i + 4), four(b, i + 4)));
        }
        out(acc)
    }

    #[target_feature(enable = "avx")]
    pub fn sq_diff(a: &[f64], b: &[f64]) -> [f64; LANES] {
        let n = whole(a.len().min(b.len()));
        let (a, b) = (&a[..n], &b[..n]);
        let mut acc = [_mm256_setzero_pd(); 2];
        for i in (0..n).step_by(LANES) {
            let d = _mm256_sub_pd(four(a, i), four(b, i));
            let e = _mm256_sub_pd(four(a, i + 4), four(b, i + 4));
            acc[0] = _mm256_add_pd(acc[0], _mm256_mul_pd(d, d));
            acc[1] = _mm256_add_pd(acc[1], _mm256_mul_pd(e, e));
        }
        out(acc)
    }

    #[target_feature(enable = "avx")]
    pub fn sq_from(data: &[f64], mean: f64) -> [f64; LANES] {
        let n = whole(data.len());
        let data = &data[..n];
        let m = _mm256_set1_pd(mean);
        let mut acc = [_mm256_setzero_pd(); 2];
        for i in (0..n).step_by(LANES) {
            let d = _mm256_sub_pd(four(data, i), m);
            let e = _mm256_sub_pd(four(data, i + 4), m);
            acc[0] = _mm256_add_pd(acc[0], _mm256_mul_pd(d, d));
            acc[1] = _mm256_add_pd(acc[1], _mm256_mul_pd(e, e));
        }
        out(acc)
    }

    /// One step of the compensated sum on four lanes: the new total, and what it lost added to `c`.
    #[inline]
    #[target_feature(enable = "avx")]
    fn step(total: __m256d, c: __m256d, x: __m256d) -> (__m256d, __m256d) {
        let sign = _mm256_set1_pd(-0.0);
        let t = _mm256_add_pd(total, x);
        let larger = _mm256_cmp_pd::<_CMP_GE_OQ>(_mm256_andnot_pd(sign, total), _mm256_andnot_pd(sign, x));
        let if_total = _mm256_add_pd(_mm256_sub_pd(total, t), x);
        let if_x = _mm256_add_pd(_mm256_sub_pd(x, t), total);
        (t, _mm256_add_pd(c, _mm256_blendv_pd(if_x, if_total, larger)))
    }

    #[target_feature(enable = "avx")]
    pub fn neumaier(data: &[f64]) -> ([f64; LANES], [f64; LANES]) {
        let n = whole(data.len());
        let data = &data[..n];
        let mut total = [_mm256_setzero_pd(); 2];
        let mut c = [_mm256_setzero_pd(); 2];
        for i in (0..n).step_by(LANES) {
            (total[0], c[0]) = step(total[0], c[0], four(data, i));
            (total[1], c[1]) = step(total[1], c[1], four(data, i + 4));
        }
        (out(total), out(c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(v: [f64; LANES]) -> [u64; LANES] {
        v.map(f64::to_bits)
    }

    /// The copy this processor runs against the plain one: the same bits, at every length around the lanes, over
    /// values of both signs and many sizes, whose sums round and whose larger term changes side.
    #[test]
    fn both_copies_give_the_same_bits() {
        let scale = |i: u32| 10f64.powi(i32::try_from(i % 23).unwrap_or(0) - 11);
        let v: Vec<f64> = (0..259u32).map(|i| (f64::from(i) * 0.7).sin() * scale(i)).collect();
        let w: Vec<f64> = (0..259u32).map(|i| (f64::from(i) * 0.3).cos() / f64::from(i % 5 + 1)).collect();
        let mut lost = false;
        for n in 0..v.len() {
            let (a, b) = (&v[..n], &w[..n]);
            assert_eq!(bits(dot(a, b)), bits(plain::dot(a, b)), "dot, {n}");
            assert_eq!(bits(sq_diff(a, b)), bits(plain::sq_diff(a, b)), "sq_diff, {n}");
            assert_eq!(bits(sq_from(a, 0.7)), bits(plain::sq_from(a, 0.7)), "sq_from, {n}");
            let (one, two) = (neumaier(a), plain::neumaier(a));
            assert_eq!((bits(one.0), bits(one.1)), (bits(two.0), bits(two.1)), "neumaier, {n}");
            lost |= one.1.iter().any(|x| *x != 0.0);
        }
        assert!(lost, "no sum rounded, so the compensation was never asked");
        // unequal lengths read the shorter; a value that is not finite takes the same side in both
        assert_eq!(bits(dot(&v[..40], &w[..17])), bits(plain::dot(&v[..40], &w[..17])));
        let first = [1.0, f64::INFINITY, -0.0, 5e-324, f64::MAX, -1.0, 0.0, 2.0];
        let odd = [first, [3.0, 1.0, 0.0, -5e-324, f64::MAX, 1e300, -0.0, 2.0]].concat();
        let (one, two) = (neumaier(&odd), plain::neumaier(&odd));
        for k in 0..LANES {
            let (c1, c2) = (one.1[k], two.1[k]);
            assert_eq!(one.0[k].to_bits(), two.0[k].to_bits(), "the total of lane {k}");
            assert!(c1.to_bits() == c2.to_bits() || (c1.is_nan() && c2.is_nan()), "what lane {k} lost: {c1}, {c2}");
        }
    }
}
