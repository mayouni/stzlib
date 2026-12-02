//! A latency histogram: samples in milliseconds, counted in 16 buckets bounded on a log-like scale plus an overflow
//! bucket; percentiles answered as the bound of the bucket the rank falls in.
//!
//! Ported from `engine/src/histogram.zig` at stzlib 9f08c4dec, function for function. The Zig functions take an
//! optional pointer and answer 0 for a null one; here the seam hands a live histogram or refuses the call, so each
//! function takes one. The Zig `std.Thread.Mutex` is a `std::sync::Mutex`.

use std::sync::{Mutex, MutexGuard};

/// Upper bounds in ms. A sample <= BOUNDS[i] and > BOUNDS[i-1] lands in bucket i; a larger one in the overflow bucket.
const BOUNDS: [f64; 16] = [0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0];
const NBUCKETS: usize = BOUNDS.len() + 1;

/// What `percentile` answers when the rank falls in the overflow bucket.
pub const OVERFLOW_MS: f64 = BOUNDS[BOUNDS.len() - 1] * 10.0;

struct Counts {
    buckets: [u64; NBUCKETS],
    total: u64,
    sum: f64,
}

pub struct Histogram {
    counts: Mutex<Counts>,
}

impl Histogram {
    fn lock(&self) -> MutexGuard<'_, Counts> {
        // the counts are plain numbers, whole after any panic, so a poisoned lock is taken back
        self.counts.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

pub fn create() -> Histogram {
    Histogram { counts: Mutex::new(Counts { buckets: [0; NBUCKETS], total: 0, sum: 0.0 }) }
}

pub fn record(h: &Histogram, value_ms: f64) {
    let mut c = h.lock();
    let idx = BOUNDS.iter().position(|b| value_ms <= *b).unwrap_or(NBUCKETS - 1);
    c.buckets[idx] += 1;
    c.total += 1;
    c.sum += value_ms;
}

/// The exact running sum of every sample (the buckets quantize, the sum does not).
pub fn sum(h: &Histogram) -> f64 {
    h.lock().sum
}

pub fn percentile(h: &Histogram, p: f64) -> f64 {
    let c = h.lock();
    if c.total == 0 {
        return 0.0;
    }
    let pp = p.clamp(0.0, 100.0);
    // The rank of the percentile sample, 1-based, rounded up. Zig converts the count with @floatFromInt, which is
    // `as f64` (round to nearest), and the rank back with @intFromFloat(@ceil(..)): p is finite (the seam refuses
    // NaN and the infinities) and clamped, so the rank lies in 0..=total and the conversion is exact.
    let target_f = (c.total as f64) * pp / 100.0;
    let target = (target_f.ceil() as u64).max(1);
    let mut cum: u64 = 0;
    for (i, n) in c.buckets.iter().enumerate() {
        cum += n;
        if cum >= target {
            return if i < BOUNDS.len() { BOUNDS[i] } else { OVERFLOW_MS };
        }
    }
    OVERFLOW_MS
}

pub fn count(h: &Histogram) -> u64 {
    h.lock().total
}

pub fn reset(h: &Histogram) {
    let mut c = h.lock();
    c.buckets = [0; NBUCKETS];
    c.total = 0;
    c.sum = 0.0;
}

/// The histogram's memory is freed when the released object is dropped; a stale handle releases nothing.
pub fn destroy(h: Option<Histogram>) {
    drop(h);
}
