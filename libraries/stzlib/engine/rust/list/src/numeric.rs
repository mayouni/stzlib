//! The numeric aggregates of a list -- sum, product, min, max, mean, median, the nth smallest and largest, variance,
//! standard deviation, ranks -- list.zig from `stz_list_sum` to `stz_list_ranked`, and the part of stats.zig they reach
//! (`Compensated`, `compensatedSum`, `varianceDivisor`, `centeredSumOfSquaresOf`), at stzlib 9f08c4dec.
//!
//! The arithmetic follows the list's storage, as list.zig's does (see stz_listcore's `Mode`): a dense int or float list
//! is summed by stats.zig's lane-parallel forms (eight compensated lanes, then a compensated combine; eight plain lanes
//! for the centered sum of squares, combined in lane order), a boxed list one item at a time through `Compensated`.
//! Both are written here operation for operation, so the doubles are Zig's to the last bit. sum, product, min, max,
//! mean, variance and standard deviation read the list as it is stored (Zig's typed resolver); median, nth and ranked
//! box it first.

use crate::list::{List, Mode, Plain, boxed, eql_cs, from_one, merge_sort, to_i64};
use stz_valuecore as core;

/// stats.zig's Compensated: Neumaier's running sum.
#[derive(Default)]
struct Compensated {
    total: f64,
    c: f64,
}

impl Compensated {
    fn add(&mut self, x: f64) {
        let t = self.total + x;
        if self.total.abs() >= x.abs() {
            self.c += (self.total - t) + x;
        } else {
            self.c += (x - t) + self.total;
        }
        self.total = t;
    }

    fn value(&self) -> f64 {
        self.total + self.c
    }
}

const SUM_LANES: usize = 8;

/// stats.zig's compensatedSumSerial: eight compensated lanes, combined with the tail through one Compensated.
fn compensated_sum_serial(data: &[f64]) -> f64 {
    let mut total = [0.0f64; SUM_LANES];
    let mut c = [0.0f64; SUM_LANES];
    let mut i = 0;
    while i + SUM_LANES <= data.len() {
        for k in 0..SUM_LANES {
            let x = data[i + k];
            let t = total[k] + x;
            c[k] += if total[k].abs() >= x.abs() { (total[k] - t) + x } else { (x - t) + total[k] };
            total[k] = t;
        }
        i += SUM_LANES;
    }
    let mut acc = Compensated::default();
    for k in 0..SUM_LANES {
        acc.add(total[k] + c[k]);
    }
    while i < data.len() {
        acc.add(data[i]);
        i += 1;
    }
    acc.value()
}

/// stats.zig's sum gate (`cpu.stats.sum_par_min_n`), at its default: no calibration store is loaded in this library.
const SUM_PAR_MIN_N: usize = 4 * 1024 * 1024;
const STATS_WORKERS: usize = 8;

/// stats.zig's compensatedSum. From the gate on, Zig splits the data into min(8, CPUs) chunks, sums each on a thread
/// and combines the partials compensated; the same chunks are summed here one after another, which gives the same
/// partials and so the same answer on the same machine.
fn compensated_sum(data: &[f64]) -> f64 {
    if data.len() >= SUM_PAR_MIN_N {
        let cpus = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        let nt = STATS_WORKERS.min(cpus);
        if nt >= 2 {
            let chunk = data.len() / nt;
            let mut acc = Compensated::default();
            for t in 0..nt {
                let lo = t * chunk;
                let hi = if t == nt - 1 { data.len() } else { lo + chunk };
                acc.add(compensated_sum_serial(&data[lo..hi]));
            }
            return acc.value();
        }
    }
    compensated_sum_serial(data)
}

/// stats.zig's centeredSumOfSquaresOf: eight lanes of (x - mean)^2, combined in lane order, then the tail.
fn centered_sum_of_squares(data: &[f64], mean: f64) -> f64 {
    let mut acc = [0.0f64; SUM_LANES];
    let mut i = 0;
    while i + SUM_LANES <= data.len() {
        for k in 0..SUM_LANES {
            let d = data[i + k] - mean;
            acc[k] += d * d;
        }
        i += SUM_LANES;
    }
    // @reduce(.Add) on floats in Zig's strict float mode: an ordered reduction from -0.0
    let mut ss = -0.0f64;
    for a in acc {
        ss += a;
    }
    while i < data.len() {
        let d = data[i] - mean;
        ss += d * d;
        i += 1;
    }
    ss
}

/// stats.zig's VarianceKind and varianceDivisor: 0 when undefined.
#[derive(Clone, Copy)]
enum Kind {
    Population,
    Sample,
}

fn variance_divisor(count: usize, kind: Kind) -> f64 {
    let as_f = |n: usize| core::int_to_float(to_i64(n));
    match kind {
        Kind::Population => {
            if count < 1 {
                0.0
            } else {
                as_f(count)
            }
        }
        Kind::Sample => {
            if count < 2 {
                0.0
            } else {
                as_f(count - 1)
            }
        }
    }
}

/// list.zig's numericVal: an int as a double (@floatFromInt), a float as it is.
fn numeric(p: &Plain) -> Option<f64> {
    match p {
        Plain::Int(n) => Some(core::int_to_float(*n)),
        Plain::Float(f) => Some(*f),
        _ => None,
    }
}

/// The list's numbers as Zig's dense array holds them, when its storage is dense int or float.
fn dense(l: &List) -> Option<std::sync::Arc<Vec<f64>>> {
    match l.mode() {
        Mode::Ints | Mode::Floats => Some(l.dense_numbers()),
        Mode::Boxed | Mode::Strs => None,
    }
}

fn numbers(l: &List) -> Vec<f64> {
    l.snaps().iter().filter_map(numeric).collect()
}

pub fn sum(l: Option<&List>) -> f64 {
    let Some(l) = l else { return 0.0 };
    match l.mode() {
        Mode::Ints => {
            let mut acc = Compensated::default();
            for &x in dense(l).unwrap_or_default().iter() {
                acc.add(x);
            }
            acc.value()
        }
        Mode::Floats => compensated_sum(&dense(l).unwrap_or_default()),
        Mode::Boxed | Mode::Strs => {
            let mut acc = Compensated::default();
            for x in numbers(l) {
                acc.add(x);
            }
            acc.value()
        }
    }
}

pub fn product(l: Option<&List>) -> f64 {
    let Some(l) = l else { return 0.0 };
    if let Some(d) = dense(l) {
        if d.is_empty() {
            return 0.0;
        }
        let mut r = 1.0;
        for &x in d.iter() {
            r *= x;
        }
        return r;
    }
    let nums = numbers(l);
    if nums.is_empty() {
        return 0.0;
    }
    let mut r = 1.0;
    for x in nums {
        r *= x;
    }
    r
}

/// The least number: a dense list starts from its first item, a boxed one from infinity (so a NaN is passed over).
pub fn min(l: Option<&List>) -> f64 {
    let Some(l) = l else { return 0.0 };
    if let Some(d) = dense(l) {
        let Some(&first) = d.first() else { return 0.0 };
        let mut m = first;
        for &x in d.iter() {
            if x < m {
                m = x;
            }
        }
        return m;
    }
    let nums = numbers(l);
    if nums.is_empty() {
        return 0.0;
    }
    let mut r = f64::INFINITY;
    for x in nums {
        if x < r {
            r = x;
        }
    }
    r
}

pub fn max(l: Option<&List>) -> f64 {
    let Some(l) = l else { return 0.0 };
    if let Some(d) = dense(l) {
        let Some(&first) = d.first() else { return 0.0 };
        let mut m = first;
        for &x in d.iter() {
            if x > m {
                m = x;
            }
        }
        return m;
    }
    let nums = numbers(l);
    if nums.is_empty() {
        return 0.0;
    }
    let mut r = f64::NEG_INFINITY;
    for x in nums {
        if x > r {
            r = x;
        }
    }
    r
}

/// The mean of a dense list's numbers, by its storage's arithmetic: a running compensated sum for ints, the
/// vectorised compensated sum for floats.
fn dense_mean(mode: Mode, d: &[f64]) -> f64 {
    if d.is_empty() {
        return 0.0;
    }
    let n = core::int_to_float(to_i64(d.len()));
    if mode == Mode::Ints {
        let mut acc = Compensated::default();
        for &x in d {
            acc.add(x);
        }
        acc.value() / n
    } else {
        compensated_sum(d) / n
    }
}

pub fn mean(l: Option<&List>) -> f64 {
    let Some(l) = l else { return 0.0 };
    match l.mode() {
        mode @ (Mode::Ints | Mode::Floats) => dense_mean(mode, &dense(l).unwrap_or_default()),
        Mode::Boxed | Mode::Strs => {
            let mut acc = Compensated::default();
            let mut count = 0.0;
            for x in numbers(l) {
                acc.add(x);
                count += 1.0;
            }
            if count > 0.0 { acc.value() / count } else { 0.0 }
        }
    }
}

fn variance_kind(l: Option<&List>, kind: Kind) -> f64 {
    let Some(l) = l else { return 0.0 };
    let mode = l.mode();
    if let Some(d) = dense(l) {
        let m = dense_mean(mode, &d);
        let divisor = variance_divisor(d.len(), kind);
        if divisor == 0.0 {
            return 0.0;
        }
        return centered_sum_of_squares(&d, m) / divisor;
    }
    let m = mean(Some(l));
    let mut acc = Compensated::default();
    let mut count = 0;
    for v in numbers(l) {
        let diff = v - m;
        acc.add(diff * diff);
        count += 1;
    }
    let divisor = variance_divisor(count, kind);
    if divisor == 0.0 {
        return 0.0;
    }
    acc.value() / divisor
}

/// The sample variance (N - 1), the library's default.
pub fn variance(l: Option<&List>) -> f64 {
    variance_kind(l, Kind::Sample)
}

pub fn variance_sample(l: Option<&List>) -> f64 {
    variance_kind(l, Kind::Sample)
}

pub fn variance_population(l: Option<&List>) -> f64 {
    variance_kind(l, Kind::Population)
}

pub fn stddev(l: Option<&List>) -> f64 {
    variance_kind(l, Kind::Sample).sqrt()
}

pub fn stddev_sample(l: Option<&List>) -> f64 {
    variance_kind(l, Kind::Sample).sqrt()
}

pub fn stddev_population(l: Option<&List>) -> f64 {
    variance_kind(l, Kind::Population).sqrt()
}

/// A copy of the items sorted by value.zig's compare, stably; descending when asked.
fn sorted(l: &List, descending: bool) -> Vec<Plain> {
    let s = l.snaps();
    if descending {
        merge_sort(s, &|a: &Plain, b: &Plain| a.compare(b) > 0)
    } else {
        merge_sort(s, &|a: &Plain, b: &Plain| a.compare(b) < 0)
    }
}

/// The middle number of the sorted items, or the mean of the two middle ones; 0 when the item there is no number.
pub fn median(l: Option<&List>) -> f64 {
    let Some(l) = boxed(l) else { return 0.0 };
    let s = sorted(l, false);
    let n = s.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        return numeric(&s[n / 2]).unwrap_or(0.0);
    }
    match (numeric(&s[n / 2 - 1]), numeric(&s[n / 2])) {
        (Some(a), Some(b)) => (a + b) / 2.0,
        _ => 0.0,
    }
}

/// The nth (from 1; 0 read as 1) smallest item as a number; 0 past the length or for an item that is no number.
pub fn nth_smallest(l: Option<&List>, n: usize) -> f64 {
    let Some(l) = boxed(l) else { return 0.0 };
    let n = from_one(n);
    if n >= l.len() {
        return 0.0;
    }
    numeric(&sorted(l, false)[n]).unwrap_or(0.0)
}

pub fn nth_largest(l: Option<&List>, n: usize) -> f64 {
    let Some(l) = boxed(l) else { return 0.0 };
    let n = from_one(n);
    if n >= l.len() {
        return 0.0;
    }
    numeric(&sorted(l, true)[n]).unwrap_or(0.0)
}

/// Each item's rank: the position (from 1) of the first equal item in the sorted copy; ties share the least rank, and
/// an item equal to nothing (NaN) ranks 1.
pub fn ranked(l: Option<&List>) -> Option<List> {
    let l = boxed(l)?;
    let s = l.snaps();
    if s.is_empty() {
        return Some(List::new());
    }
    let sorted = sorted(l, false);
    let out: Vec<Plain> = s
        .iter()
        .map(|item| {
            let rank = sorted.iter().position(|x| eql_cs(item, x, true)).map_or(1, |j| to_i64(j) + 1);
            Plain::Int(rank)
        })
        .collect();
    Some(List::from_plains(&out))
}

#[cfg(test)]
mod tests {
    use super::*;

    // stats.zig's pathological case: a thousand ones after 1e16 are kept by the compensated sum
    #[test]
    fn compensated_keeps_the_tail() {
        let mut data = vec![1e16];
        data.extend(std::iter::repeat_n(1.0, 1000));
        assert_eq!(compensated_sum(&data), 10_000_000_000_001_000.0);
        let mut acc = Compensated::default();
        for x in &data {
            acc.add(*x);
        }
        assert_eq!(acc.value(), 10_000_000_000_001_000.0);
        assert_eq!(centered_sum_of_squares(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0], 5.0), 60.0);
    }
}
