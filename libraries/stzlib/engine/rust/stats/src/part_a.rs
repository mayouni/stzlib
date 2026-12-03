//! STATS-SPLIT-01 part (a): the descriptive statistics of a data set (`stzenginestats*`, 32 names) and the resident
//! number buffer (`stzenginenumbuf*`, 22 names). Ported from `engine/src/stats.zig`, `numbuf.zig` and their part of
//! `ring_bridge_stats.zig` at stzlib 9f08c4dec, function for function; the shared arithmetic is in `numeric.rs`.
//!
//! As in Zig: a data set keeps its values and a sorted copy; the default variance is the SAMPLE one (N - 1); the
//! percentile is linear between ranks; a buffer is 1-based, zero-filled, changed in place, and answers 0 or the
//! neutral value for an index outside it; the null handle 0 is "no data set" or "no buffer" and answers 0.
//!
//! Differences from the Zig column, recorded in the report of STATS-SPLIT-01 (a):
//! * a list item that is not a number is refused (Zig reads it as 0); a NaN in a data set is refused, since the data
//!   is sorted and NaN has no place in an order (Zig sorts it to an arbitrary place);
//! * a handle that is no longer live, or of another kind, is refused (the seam's rule): Zig reads a freed data set as
//!   none, and reads a buffer's handle after `numbuffree` as a live buffer, since its bridge frees the buffer without
//!   releasing the handle (a later call reads freed memory; a second free frees it twice);
//! * a trim percent below 0 or NaN is refused, and a trim past half the values answers the mean whatever its size
//!   (Zig stops the host on the first two, and on a percent so large the trimmed count passes a 64-bit integer);
//! * the regression's text "slope,intercept" is answered whole (Zig writes it into 128 bytes and answers an empty text
//!   past them, a slope of 1e200 for one);
//! * a buffer of a size the machine cannot allocate answers the null handle 0, as Zig does -- never a stop.

use crate::lists::{self, Reply};
use crate::numeric::{self, VarianceKind, compensated_sum, f64_of, index_of, percentile, sort_asc, variance_about};
use crate::part_e::zmath;
use std::cell::RefCell;
use std::ffi::c_int;
use stz_seam::{Answer, RppVal};

// ---- the data set ---------------------------------------------------------------------------------------------------

/// A data set: its values in the order given, and sorted.
pub struct Stats {
    data: Vec<f64>,
    sorted: Vec<f64>,
}

impl Stats {
    fn new(data: Vec<f64>) -> Stats {
        let mut sorted = data.clone();
        sort_asc(&mut sorted);
        Stats { data, sorted }
    }

    fn n(&self) -> usize {
        self.data.len()
    }
}

fn mean_of(s: &Stats) -> f64 {
    numeric::mean(&s.data)
}

pub fn stats_free(s: Option<Stats>) {
    drop(s);
}

pub fn stats_count(s: Option<&Stats>) -> usize {
    s.map_or(0, Stats::n)
}

pub fn stats_mean(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, mean_of)
}

pub fn stats_sum(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, |s| compensated_sum(&s.data))
}

pub fn stats_min(s: Option<&Stats>) -> f64 {
    s.and_then(|s| s.sorted.first().copied()).unwrap_or(0.0)
}

pub fn stats_max(s: Option<&Stats>) -> f64 {
    s.and_then(|s| s.sorted.last().copied()).unwrap_or(0.0)
}

pub fn stats_range(s: Option<&Stats>) -> f64 {
    match s {
        Some(s) if s.n() > 0 => s.sorted[s.n() - 1] - s.sorted[0],
        _ => 0.0,
    }
}

pub fn stats_median(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, |s| percentile(&s.sorted, 50.0))
}

/// The documented default: the SAMPLE variance.
pub fn stats_variance(s: Option<&Stats>) -> f64 {
    stats_variance_sample(s)
}

pub fn stats_std_dev(s: Option<&Stats>) -> f64 {
    stats_std_dev_sample(s)
}

pub fn stats_variance_sample(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, |s| variance_about(&s.data, mean_of(s), VarianceKind::Sample))
}

pub fn stats_variance_population(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, |s| variance_about(&s.data, mean_of(s), VarianceKind::Population))
}

pub fn stats_std_dev_sample(s: Option<&Stats>) -> f64 {
    stats_variance_sample(s).sqrt()
}

pub fn stats_std_dev_population(s: Option<&Stats>) -> f64 {
    stats_variance_population(s).sqrt()
}

pub fn stats_coeff_of_variation(s: Option<&Stats>) -> f64 {
    let Some(s) = s else {
        return 0.0;
    };
    let m = mean_of(s);
    if m == 0.0 {
        return 0.0;
    }
    (variance_about(&s.data, m, VarianceKind::Sample).sqrt() / m.abs()) * 100.0
}

/// The p-th percentile, p a number from 0 to 100 (the Zig bridge refuses anything else, and so does this one).
pub fn stats_percentile(s: Option<&Stats>, p: f64) -> Result<f64, String> {
    if p.is_nan() || !(0.0..=100.0).contains(&p) {
        return Err(String::from("the percent must be a number from 0 to 100"));
    }
    Ok(s.map_or(0.0, |s| percentile(&s.sorted, p)))
}

pub fn stats_q1(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, |s| percentile(&s.sorted, 25.0))
}

pub fn stats_q2(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, |s| percentile(&s.sorted, 50.0))
}

pub fn stats_q3(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, |s| percentile(&s.sorted, 75.0))
}

pub fn stats_iqr(s: Option<&Stats>) -> f64 {
    s.map_or(0.0, |s| percentile(&s.sorted, 75.0) - percentile(&s.sorted, 25.0))
}

/// The adjusted sample skewness: n / ((n-1)(n-2)) times the sum of the cubed standard scores; 0 below three values or
/// with no spread.
pub fn stats_skewness(s: Option<&Stats>) -> f64 {
    let Some(s) = s else {
        return 0.0;
    };
    if s.n() < 3 {
        return 0.0;
    }
    let m = mean_of(s);
    let sd = variance_about(&s.data, m, VarianceKind::Sample).sqrt();
    if sd == 0.0 {
        return 0.0;
    }
    let n_f = f64_of(s.n());
    let mut sum3 = 0.0;
    for &v in &s.data {
        let d = (v - m) / sd;
        sum3 += d * d * d;
    }
    (n_f / ((n_f - 1.0) * (n_f - 2.0))) * sum3
}

/// The adjusted sample excess kurtosis; 0 below four values or with no spread.
pub fn stats_kurtosis(s: Option<&Stats>) -> f64 {
    let Some(s) = s else {
        return 0.0;
    };
    if s.n() < 4 {
        return 0.0;
    }
    let m = mean_of(s);
    let sd = variance_about(&s.data, m, VarianceKind::Sample).sqrt();
    if sd == 0.0 {
        return 0.0;
    }
    let n_f = f64_of(s.n());
    let mut sum4 = 0.0;
    for &v in &s.data {
        let d = (v - m) / sd;
        sum4 += d * d * d * d;
    }
    let k = (n_f * (n_f + 1.0)) / ((n_f - 1.0) * (n_f - 2.0) * (n_f - 3.0)) * sum4;
    k - (3.0 * (n_f - 1.0) * (n_f - 1.0)) / ((n_f - 2.0) * (n_f - 3.0))
}

/// The geometric mean; 0 when a value is 0 or below. The logarithm and the exponential are compiler_rt's (`zmath`).
pub fn stats_geometric_mean(s: Option<&Stats>) -> f64 {
    let Some(s) = s else {
        return 0.0;
    };
    if s.n() == 0 {
        return 0.0;
    }
    let mut log_sum = 0.0;
    for &v in &s.data {
        if v <= 0.0 {
            return 0.0;
        }
        log_sum += zmath::log(v);
    }
    zmath::exp(log_sum / f64_of(s.n()))
}

/// The harmonic mean; 0 when a value is 0.
pub fn stats_harmonic_mean(s: Option<&Stats>) -> f64 {
    let Some(s) = s else {
        return 0.0;
    };
    if s.n() == 0 {
        return 0.0;
    }
    let mut recip_sum = 0.0;
    for &v in &s.data {
        if v == 0.0 {
            return 0.0;
        }
        recip_sum += 1.0 / v;
    }
    f64_of(s.n()) / recip_sum
}

/// 1 when a value lies outside Tukey's fences from the percentile quartiles (1.5 interquartile ranges), else 0.
pub fn stats_contains_outliers(s: Option<&Stats>) -> i32 {
    let Some(s) = s else {
        return 0;
    };
    let q1 = percentile(&s.sorted, 25.0);
    let q3 = percentile(&s.sorted, 75.0);
    let iqr = q3 - q1;
    let lower = q1 - 1.5 * iqr;
    let upper = q3 + 1.5 * iqr;
    i32::from(s.data.iter().any(|&v| v < lower || v > upper))
}

/// The mean of the sorted values with floor(n * pct / 100) taken off each end; the whole mean when that leaves none.
pub fn stats_trimmed_mean(s: Option<&Stats>, trim_pct: f64) -> Result<f64, String> {
    if trim_pct.is_nan() || trim_pct < 0.0 {
        return Err(format!("{trim_pct} is no percent to trim: a number from 0 is wanted"));
    }
    let Some(s) = s else {
        return Ok(0.0);
    };
    if s.n() == 0 {
        return Ok(0.0);
    }
    let trim_f = (f64_of(s.n()) * trim_pct / 100.0).floor();
    if trim_f * 2.0 >= f64_of(s.n()) {
        return Ok(mean_of(s));
    }
    let trim_n = index_of(trim_f).unwrap_or(0);
    Ok(numeric::mean(&s.sorted[trim_n..s.n() - trim_n]))
}

/// The first `n` values of both data sets, n the smaller count, and their means; None below two.
fn paired<'a>(a: Option<&'a Stats>, b: Option<&'a Stats>) -> Option<(&'a [f64], &'a [f64], f64, f64)> {
    let (a, b) = (a?, b?);
    let n = a.n().min(b.n());
    if n < 2 {
        return None;
    }
    let (x, y) = (&a.data[..n], &b.data[..n]);
    Some((x, y, numeric::mean(x), numeric::mean(y)))
}

pub fn stats_correlation(a: Option<&Stats>, b: Option<&Stats>) -> f64 {
    let Some((x, y, ma, mb)) = paired(a, b) else {
        return 0.0;
    };
    let (mut cov, mut va, mut vb) = (0.0, 0.0, 0.0);
    for i in 0..x.len() {
        let da = x[i] - ma;
        let db = y[i] - mb;
        cov += da * db;
        va += da * da;
        vb += db * db;
    }
    let denom = (va * vb).sqrt();
    if denom == 0.0 {
        return 0.0;
    }
    cov / denom
}

pub fn stats_covariance(a: Option<&Stats>, b: Option<&Stats>) -> f64 {
    let Some((x, y, ma, mb)) = paired(a, b) else {
        return 0.0;
    };
    let mut cov = 0.0;
    for i in 0..x.len() {
        cov += (x[i] - ma) * (y[i] - mb);
    }
    cov / f64_of(x.len() - 1)
}

/// The least-squares line of b on a as the text "slope,intercept", each written as Zig's `{d}` writes a double; an
/// empty text below two values, or when the first data set has no spread.
pub fn stats_regression(a: Option<&Stats>, b: Option<&Stats>) -> Vec<u8> {
    let Some((x, y, ma, mb)) = paired(a, b) else {
        return Vec::new();
    };
    let (mut ss_xy, mut ss_xx) = (0.0, 0.0);
    for i in 0..x.len() {
        let da = x[i] - ma;
        ss_xy += da * (y[i] - mb);
        ss_xx += da * da;
    }
    if ss_xx == 0.0 {
        return Vec::new();
    }
    let slope = ss_xy / ss_xx;
    let intercept = mb - slope * ma;
    format!("{},{}", numeric::zig_decimal(slope), numeric::zig_decimal(intercept)).into_bytes()
}

/// stats.zig's `computeRanks`: 1-based ranks, ties given their average rank.
fn ranks(data: &[f64]) -> Vec<f64> {
    let n = data.len();
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&i, &j| data[i].partial_cmp(&data[j]).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = vec![0.0; n];
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && data[idx[j]] == data[idx[i]] {
            j += 1;
        }
        let avg = f64_of(i + j) / 2.0 + 0.5;
        for &k in &idx[i..j] {
            out[k] = avg;
        }
        i = j;
    }
    out
}

/// Spearman's rank correlation, 1 - 6 sum(d^2) / (n (n^2 - 1)).
pub fn stats_rank_correlation(a: Option<&Stats>, b: Option<&Stats>) -> f64 {
    let Some((x, y, _, _)) = paired(a, b) else {
        return 0.0;
    };
    let (ra, rb) = (ranks(x), ranks(y));
    let mut d2_sum = 0.0;
    for i in 0..x.len() {
        let d = ra[i] - rb[i];
        d2_sum += d * d;
    }
    let n_f = f64_of(x.len());
    1.0 - (6.0 * d2_sum) / (n_f * (n_f * n_f - 1.0))
}

/// stz_stats_weighted_mean over the first n values and weights, n the shorter length; 0 when the weights sum to 0.
fn weighted_mean(data: &[f64], weights: &[f64]) -> f64 {
    let n = data.len().min(weights.len());
    if n == 0 {
        return 0.0;
    }
    let (mut wsum, mut vwsum) = (0.0, 0.0);
    for i in 0..n {
        vwsum += data[i] * weights[i];
        wsum += weights[i];
    }
    if wsum == 0.0 {
        return 0.0;
    }
    vwsum / wsum
}

// ---- the number buffer ----------------------------------------------------------------------------------------------

/// A buffer of doubles the engine owns, changed in place.
pub struct NumBuf {
    data: RefCell<Vec<f64>>,
}

impl NumBuf {
    /// n zeros; None when the machine cannot allocate them, as Zig answers null.
    fn zeros(n: usize) -> Option<NumBuf> {
        let mut v: Vec<f64> = Vec::new();
        v.try_reserve_exact(n).ok()?;
        v.resize(n, 0.0);
        Some(NumBuf { data: RefCell::new(v) })
    }
}

pub fn numbuf_new(n: usize) -> Option<NumBuf> {
    NumBuf::zeros(n)
}

/// The buffer is released when the object is dropped; the bridge answers 1 whatever it was given.
pub fn numbuf_free(b: Option<NumBuf>) -> i32 {
    drop(b);
    1
}

pub fn numbuf_len(b: Option<&NumBuf>) -> usize {
    b.map_or(0, |b| b.data.borrow().len())
}

pub fn numbuf_clone(b: Option<&NumBuf>) -> Option<NumBuf> {
    let b = b?;
    let src = b.data.borrow();
    let out = NumBuf::zeros(src.len())?;
    out.data.borrow_mut().copy_from_slice(&src);
    Some(out)
}

/// Element i, 1-based; 0 outside the buffer.
pub fn numbuf_get(b: Option<&NumBuf>, i: usize) -> f64 {
    let Some(b) = b else {
        return 0.0;
    };
    let d = b.data.borrow();
    if i == 0 || i > d.len() {
        return 0.0;
    }
    d[i - 1]
}

/// Sets element i, 1-based: 1, or 0 outside the buffer.
pub fn numbuf_set(b: Option<&NumBuf>, i: usize, v: f64) -> i32 {
    let Some(b) = b else {
        return 0;
    };
    let mut d = b.data.borrow_mut();
    if i == 0 || i > d.len() {
        return 0;
    }
    d[i - 1] = v;
    1
}

/// Every element set to v; the bridge answers 1.
pub fn numbuf_fill(b: Option<&NumBuf>, v: f64) -> i32 {
    if let Some(b) = b {
        b.data.borrow_mut().fill(v);
    }
    1
}

/// start, start + step, ... one per element; the bridge answers 1.
pub fn numbuf_range(b: Option<&NumBuf>, start: f64, step: f64) -> i32 {
    if let Some(b) = b {
        let mut v = start;
        for slot in b.data.borrow_mut().iter_mut() {
            *slot = v;
            v += step;
        }
    }
    1
}

pub fn numbuf_add_scalar(b: Option<&NumBuf>, v: f64) -> i32 {
    if let Some(b) = b {
        for x in b.data.borrow_mut().iter_mut() {
            *x += v;
        }
    }
    1
}

pub fn numbuf_scale(b: Option<&NumBuf>, v: f64) -> i32 {
    if let Some(b) = b {
        for x in b.data.borrow_mut().iter_mut() {
            *x *= v;
        }
    }
    1
}

/// Element by element, b op o in place: 1, or 0 for no buffer or two lengths. The same buffer given twice reads each
/// element before it is written, as Zig's loop does.
fn elementwise(b: Option<&NumBuf>, o: Option<&NumBuf>, op: fn(&mut f64, f64)) -> i32 {
    let (Some(b), Some(o)) = (b, o) else {
        return 0;
    };
    if std::ptr::eq(b, o) {
        for x in b.data.borrow_mut().iter_mut() {
            let y = *x;
            op(x, y);
        }
        return 1;
    }
    let mut d = b.data.borrow_mut();
    let e = o.data.borrow();
    if d.len() != e.len() {
        return 0;
    }
    for (x, &y) in d.iter_mut().zip(e.iter()) {
        op(x, y);
    }
    1
}

pub fn numbuf_add(b: Option<&NumBuf>, o: Option<&NumBuf>) -> i32 {
    elementwise(b, o, |x, y| *x += y)
}

pub fn numbuf_sub(b: Option<&NumBuf>, o: Option<&NumBuf>) -> i32 {
    elementwise(b, o, |x, y| *x -= y)
}

pub fn numbuf_mul(b: Option<&NumBuf>, o: Option<&NumBuf>) -> i32 {
    elementwise(b, o, |x, y| *x *= y)
}

pub fn numbuf_sum(b: Option<&NumBuf>) -> f64 {
    b.map_or(0.0, |b| compensated_sum(&b.data.borrow()))
}

pub fn numbuf_mean(b: Option<&NumBuf>) -> f64 {
    let Some(b) = b else {
        return 0.0;
    };
    let d = b.data.borrow();
    if d.is_empty() {
        return 0.0;
    }
    compensated_sum(&d) / f64_of(d.len())
}

pub fn numbuf_min(b: Option<&NumBuf>) -> f64 {
    let Some(b) = b else {
        return 0.0;
    };
    let d = b.data.borrow();
    let Some(&first) = d.first() else {
        return 0.0;
    };
    let mut m = first;
    for &x in d.iter() {
        if x < m {
            m = x;
        }
    }
    m
}

pub fn numbuf_max(b: Option<&NumBuf>) -> f64 {
    let Some(b) = b else {
        return 0.0;
    };
    let d = b.data.borrow();
    let Some(&first) = d.first() else {
        return 0.0;
    };
    let mut m = first;
    for &x in d.iter() {
        if x > m {
            m = x;
        }
    }
    m
}

/// The dot product, through similarity.zig's lanes as numbuf.zig asks; 0 for no buffer or two lengths.
pub fn numbuf_dot(b: Option<&NumBuf>, o: Option<&NumBuf>) -> f64 {
    let (Some(b), Some(o)) = (b, o) else {
        return 0.0;
    };
    let (d, e) = (b.data.borrow(), o.data.borrow());
    if d.len() != e.len() {
        return 0.0;
    }
    numeric::dot_lanes(&d, &e)
}

/// The variance, kind 0 the population one and any other kind the sample one, asked of stats.zig's convention.
pub fn numbuf_variance(b: Option<&NumBuf>, kind: i32) -> f64 {
    let Some(b) = b else {
        return 0.0;
    };
    let k = if kind == 0 { VarianceKind::Population } else { VarianceKind::Sample };
    numeric::variance_of(&b.data.borrow(), k)
}

pub fn numbuf_stddev(b: Option<&NumBuf>, kind: i32) -> f64 {
    numbuf_variance(b, kind).sqrt()
}

// ---- the natives that take or answer a list ---------------------------------------------------------------------------

/// statscreate(list): a data set of the numbers (flat, or rows walked row by row); the null handle 0 for an empty or
/// ragged list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn stats_create(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginestatscreate", args, argc, out, |a, vals| {
            a.expect(1)?;
            let Some(data) = lists::numbers(a, vals, 1)? else {
                return Ok(Reply::Value(Answer::Int(0)));
            };
            if data.iter().any(|v| v.is_nan()) {
                return Err(a.refuse(String::from("argument 1 holds NaN, which has no place in a data set")));
            }
            Ok(Reply::Value(stz_seam::store(Stats::new(data), a)?))
        })
    }
}

/// statsweightedmean(values, weights): the weighted mean over the shorter length; 0 for an empty list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn stats_weighted_mean(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginestatsweightedmean", args, argc, out, |a, vals| {
            a.expect(2)?;
            let data = lists::numbers(a, vals, 1)?;
            let weights = lists::numbers(a, vals, 2)?;
            let v = match (data, weights) {
                (Some(d), Some(w)) => weighted_mean(&d, &w),
                _ => 0.0,
            };
            Ok(Reply::Value(Answer::Num(v)))
        })
    }
}

/// numbuffromlist(list): a buffer holding the numbers (flat, or rows walked row by row); the null handle 0 for an
/// empty or ragged list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn numbuf_from_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginenumbuffromlist", args, argc, out, |a, vals| {
            a.expect(1)?;
            let Some(data) = lists::numbers(a, vals, 1)? else {
                return Ok(Reply::Value(Answer::Int(0)));
            };
            let Some(b) = NumBuf::zeros(data.len()) else {
                return Ok(Reply::Value(Answer::Int(0)));
            };
            b.data.borrow_mut().copy_from_slice(&data);
            Ok(Reply::Value(stz_seam::store(b, a)?))
        })
    }
}

/// numbuftolist(buffer): its numbers as a list; the number 0 for the null handle, as the Zig bridge answers it.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn numbuf_to_list(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginenumbuftolist", args, argc, out, |a, _| {
            a.expect(1)?;
            match a.nullable::<NumBuf>(1)? {
                Some(b) => Ok(Reply::numbers(b.data.borrow().iter().copied())),
                None => Ok(Reply::Value(Answer::Int(0))),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[f64]) -> Stats {
        Stats::new(v.to_vec())
    }

    #[test]
    fn a_data_set_answers_as_stats_zig_does() {
        let d = set(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]);
        let s = Some(&d);
        assert_eq!((stats_mean(s), stats_median(s), stats_q1(s), stats_q3(s), stats_iqr(s)), (5.0, 4.5, 4.0, 5.5, 1.5));
        assert_eq!(stats_variance_population(s), 4.0);
        assert!((stats_kurtosis(s) - 0.940625).abs() < 1e-12);
        assert!((stats_skewness(s) - 0.8184875533567997).abs() < 1e-12);
        assert_eq!(stats_trimmed_mean(s, 25.0), Ok(4.5));
        assert_eq!(stats_trimmed_mean(s, 1e300), Ok(5.0));
        assert!(stats_trimmed_mean(s, -10.0).is_err());
        assert_eq!(stats_contains_outliers(s), 1);
        assert_eq!(stats_regression(s, s), b"1,0".to_vec());
        let x = set(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        let y = set(&[3.0, 2.0, 2.0, 3.0, 5.0]);
        assert_eq!(stats_regression(Some(&x), Some(&y)), b"0.5,1.5".to_vec());
        let yr = set(&[10.0, 8.0, 6.0, 4.0, 2.0]);
        assert_eq!(stats_regression(Some(&x), Some(&yr)), b"-2,12".to_vec());
        assert_eq!(stats_rank_correlation(Some(&x), Some(&yr)), -1.0);
        let a = set(&[1.0, 2.0, 2.0, 3.0]);
        let b = set(&[1.0, 2.0, 3.0, 4.0]);
        assert!((stats_rank_correlation(Some(&a), Some(&b)) - 0.95).abs() < 1e-12);
        let big = set(&[0.0, 1.0]);
        let tall = set(&[0.0, 1e200]);
        assert!(stats_regression(Some(&big), Some(&tall)).len() > 128);
    }

    #[test]
    fn a_buffer_answers_as_numbuf_zig_does() {
        let b = numbuf_new(4).unwrap();
        numbuf_range(Some(&b), 1.0, 1.0);
        numbuf_scale(Some(&b), 2.0);
        numbuf_add_scalar(Some(&b), 1.0);
        assert_eq!(numbuf_sum(Some(&b)), 24.0);
        assert_eq!(numbuf_mul(Some(&b), Some(&b)), 1);
        assert_eq!(*b.data.borrow(), vec![9.0, 25.0, 49.0, 81.0]);
        let big = numbuf_new(4_194_304).unwrap();
        numbuf_range(Some(&big), 1.0, 1.0);
        assert_eq!(numbuf_sum(Some(&big)), 8_796_095_119_360.0);
        assert!((numbuf_variance(Some(&big), 0) - 1_466_015_503_701.25).abs() < 1000.0);
    }
}
