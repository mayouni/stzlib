//! The arithmetic every part of the stats group shares, ported from `engine/src/stats.zig` and `calib.zig` at stzlib
//! 9f08c4dec: THE summation (lane-parallel Neumaier), THE centered sum of squares, THE variance convention, the
//! percentile, the calibration gates, and the conversions between counts and doubles. stats.zig says of each "it lives
//! here, and only here"; so it does in Rust, and parts (b) to (e) ask this module rather than writing their own.
//!
//! The order of every operation is Zig's, so the doubles agree bit for bit and not only nearly:
//! * a sum runs in eight lanes, each compensated, the lanes combined through one scalar compensated accumulator in lane
//!   order, then the tail;
//! * the centered sum of squares runs in eight lanes, reduced lane 0 first (`@reduce(.Add)` in Zig's strict float
//!   mode adds in order), then the tail;
//! * past a calibration gate (4 Mi values for a sum, 1 Mi for a sum of squares, or `stz_calibration.txt`) Zig cuts the
//!   data into one chunk per worker (at most 8, the processors the machine counts) and sums the partials compensated in
//!   order; here the chunks are reduced one after the other, which gives the same bits.

use std::sync::OnceLock;

/// stats.zig's lane count.
pub const SUM_LANES: usize = 8;
/// stats.zig's most workers for one reduction.
const STATS_WORKERS: usize = 8;

/// A count as the double nearest it, as Zig's @floatFromInt gives it: the high half times 2^32 is exact, and the one
/// addition rounds once, to nearest.
pub fn f64_of(n: usize) -> f64 {
    let n = u64::try_from(n).unwrap_or(u64::MAX);
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xFFFF_FFFF).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// A double that is whole and not negative (a floor already taken) as an index; None past usize.
pub fn index_of(f: f64) -> Option<usize> {
    stz_seam::exact_u64(f).and_then(|n| usize::try_from(n).ok())
}

/// stats.zig's `Compensated`: Neumaier summation, one value at a time.
#[derive(Default, Clone, Copy)]
pub struct Compensated {
    total: f64,
    c: f64,
}

impl Compensated {
    pub fn add(&mut self, x: f64) {
        let t = self.total + x;
        if self.total.abs() >= x.abs() {
            self.c += (self.total - t) + x;
        } else {
            self.c += (x - t) + self.total;
        }
        self.total = t;
    }

    pub fn value(&self) -> f64 {
        self.total + self.c
    }
}

/// stats.zig's `compensatedSumSerial`.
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

/// stats.zig's `centeredSumOfSquaresOf(f64, ..)`.
fn centered_ss_serial(data: &[f64], mean: f64) -> f64 {
    let mut acc = [0.0f64; SUM_LANES];
    let mut i = 0;
    while i + SUM_LANES <= data.len() {
        for k in 0..SUM_LANES {
            let d = data[i + k] - mean;
            acc[k] += d * d;
        }
        i += SUM_LANES;
    }
    let mut ss = acc[0];
    for a in &acc[1..] {
        ss += *a;
    }
    while i < data.len() {
        let d = data[i] - mean;
        ss += d * d;
        i += 1;
    }
    ss
}

/// stats.zig's `threadedReduce`, chunk by chunk; None where Zig declines (fewer than two processors).
fn chunked_reduce(data: &[f64], mean: f64, sum: bool) -> Option<f64> {
    let cpus = std::thread::available_parallelism().ok()?.get();
    let nt = cpus.min(STATS_WORKERS);
    if nt < 2 {
        return None;
    }
    let chunk = data.len() / nt;
    let one = |t: usize| {
        let lo = t * chunk;
        let hi = if t == nt - 1 { data.len() } else { lo + chunk };
        let part = &data[lo..hi];
        if sum { compensated_sum_serial(part) } else { centered_ss_serial(part, mean) }
    };
    // One thread per chunk, as stats.zig's threadedReduce; a chunk whose thread cannot start, or ends without an
    // answer, is computed here. The chunks' answers are added in chunk order, so the result is the same either way.
    let one = &one;
    let parts: Vec<f64> = std::thread::scope(|sc| {
        let handles: Vec<_> = (0..nt).map(|t| std::thread::Builder::new().spawn_scoped(sc, move || one(t)).ok()).collect();
        handles.into_iter().enumerate().map(|(t, h)| h.and_then(|h| h.join().ok()).unwrap_or_else(|| one(t))).collect()
    });
    let mut acc = Compensated::default();
    for v in parts {
        acc.add(v);
    }
    Some(acc.value())
}

/// THE summation: stats.zig's `compensatedSum`.
pub fn compensated_sum(data: &[f64]) -> f64 {
    if data.len() >= gate(b"cpu.stats.sum_par_min_n", 4_194_304.0)
        && let Some(v) = chunked_reduce(data, 0.0, true)
    {
        return v;
    }
    compensated_sum_serial(data)
}

/// THE centered sum of squares: stats.zig's `centeredSumOfSquares`.
pub fn centered_ss(data: &[f64], mean: f64) -> f64 {
    if data.len() >= gate(b"cpu.stats.css_par_min_n", 1_048_576.0)
        && let Some(v) = chunked_reduce(data, mean, false)
    {
        return v;
    }
    centered_ss_serial(data, mean)
}

/// stats.zig's `computeMean`: the compensated sum over the count; 0 for no value.
pub fn mean(data: &[f64]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    compensated_sum(data) / f64_of(data.len())
}

/// stats.zig's variance convention: divide by N (population) or N - 1 (sample).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum VarianceKind {
    Population,
    Sample,
}

/// stats.zig's `varianceDivisor`: 0 when undefined (a sample variance needs two values, a population one one).
pub fn variance_divisor(count: usize, kind: VarianceKind) -> f64 {
    match kind {
        VarianceKind::Population => {
            if count < 1 {
                0.0
            } else {
                f64_of(count)
            }
        }
        VarianceKind::Sample => {
            if count < 2 {
                0.0
            } else {
                f64_of(count - 1)
            }
        }
    }
}

/// stats.zig's `computeVarianceKind`: about a mean already computed.
pub fn variance_about(data: &[f64], mean: f64, kind: VarianceKind) -> f64 {
    let divisor = variance_divisor(data.len(), kind);
    if divisor == 0.0 {
        return 0.0;
    }
    centered_ss(data, mean) / divisor
}

/// stats.zig's `varianceOf`: the variance, end to end.
pub fn variance_of(data: &[f64], kind: VarianceKind) -> f64 {
    let divisor = variance_divisor(data.len(), kind);
    if divisor == 0.0 {
        return 0.0;
    }
    centered_ss(data, mean(data)) / divisor
}

/// stats.zig's `computePercentile` over sorted values: linear between the two ranks around p/100 * (n - 1); the
/// percent clamped to 0..100, NaN read as 0.
pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let n_f = f64_of(sorted.len());
    let pc = if p.is_nan() { 0.0 } else { p.min(100.0).max(0.0) };
    let rank = pc / 100.0 * (n_f - 1.0);
    let lo = index_of(rank.floor()).unwrap_or(0).min(sorted.len() - 1);
    let hi = (lo + 1).min(sorted.len() - 1);
    let frac = rank - rank.floor();
    sorted[lo] * (1.0 - frac) + sorted[hi] * frac
}

/// similarity.zig's dot product, which numbuf.zig delegates to: eight lanes reduced in order, then the tail. The
/// crate's one copy: `part_e::similarity::stz_sim_dot_product` (lbfgs.zig's and ann.zig's) calls it.
pub fn dot_lanes(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    let mut acc = [0.0f64; SUM_LANES];
    let mut i = 0;
    while i + SUM_LANES <= n {
        for k in 0..SUM_LANES {
            acc[k] += a[i + k] * b[i + k];
        }
        i += SUM_LANES;
    }
    let mut dot = acc[0];
    for x in &acc[1..] {
        dot += *x;
    }
    while i < n {
        dot += a[i] * b[i];
        i += 1;
    }
    dot
}

/// The sort every part of the group uses for numbers: ascending by `<`, ties kept in the order given -- Zig's
/// `std.mem.sort` with `std.sort.asc(f64)`, a stable sort. NaN is kept out by the callers (a data set refuses it).
pub fn sort_asc(v: &mut [f64]) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
}

/// A double as Zig's `{d}` writes it: the shortest digits that read back the same, in plain decimal notation (no
/// exponent), `nan` and `-nan`, `inf` and `-inf`.
pub fn zig_decimal(v: f64) -> String {
    if v.is_nan() {
        return String::from(if v.is_sign_negative() { "-nan" } else { "nan" });
    }
    format!("{v}")
}

// ---- calib.zig: the one calibration store --------------------------------------------------------------------------

fn trim<'a>(s: &'a [u8], set: &[u8]) -> &'a [u8] {
    let start = s.iter().position(|b| !set.contains(b)).unwrap_or(s.len());
    let end = s.iter().rposition(|b| !set.contains(b)).map_or(start, |e| e + 1);
    &s[start..end.max(start)]
}

/// calib.zig's store: `stz_calibration.txt` in the working directory, read once (its first 16 KiB): `key = value`
/// lines, `#` comments, at most 64 keys, a later line of a key replacing its value. No file: no entry.
fn calibration() -> &'static [(Vec<u8>, f64)] {
    static STORE: OnceLock<Vec<(Vec<u8>, f64)>> = OnceLock::new();
    STORE.get_or_init(|| {
        let mut entries: Vec<(Vec<u8>, f64)> = Vec::new();
        let Ok(bytes) = std::fs::read("stz_calibration.txt") else {
            return entries;
        };
        let text = &bytes[..bytes.len().min(16 * 1024)];
        for raw in text.split(|&b| b == b'\n') {
            let line = trim(raw, b" \t\r");
            if line.is_empty() || line[0] == b'#' {
                continue;
            }
            let Some(eq) = line.iter().position(|&b| b == b'=') else {
                continue;
            };
            let key = trim(&line[..eq], b" \t");
            let val = std::str::from_utf8(trim(&line[eq + 1..], b" \t")).ok().and_then(|s| s.parse::<f64>().ok());
            let Some(val) = val else {
                continue;
            };
            if key.is_empty() {
                continue;
            }
            if let Some(e) = entries.iter_mut().find(|e| e.0 == key) {
                e.1 = val;
            } else if entries.len() < 64 {
                entries.push((key.to_vec(), val));
            }
        }
        entries
    })
}

/// calib.zig's `Gate.valueUsize`: the file's value for the key, or the default; 0 below 1, every size from 2^63.
pub fn gate(key: &[u8], default: f64) -> usize {
    let v = calibration().iter().find(|e| e.0 == key).map_or(default, |e| e.1);
    if v.is_nan() || v <= 0.0 {
        // a NaN in the file stops the host in Zig (@intFromFloat); here it reads as no gate
        return 0;
    }
    if v >= 9_223_372_036_854_775_808.0 {
        return usize::MAX;
    }
    index_of(v.trunc()).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_and_variances_as_stats_zig_does() {
        let mut v = vec![1.0; 1001];
        v[0] = 1e16;
        assert_eq!(compensated_sum(&v), 1e16 + 1000.0);
        let d = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
        assert_eq!(variance_of(&d, VarianceKind::Population), 4.0);
        assert_eq!(percentile(&d, 50.0), 4.5);
        assert_eq!(percentile(&d, 75.0), 5.5);
        assert_eq!(f64_of(9_007_199_254_740_993), 9_007_199_254_740_992.0);
        assert_eq!(zig_decimal(0.5), "0.5");
        assert_eq!(zig_decimal(2.0), "2");
        assert_eq!(zig_decimal(1e21), "1000000000000000000000");
        assert_eq!(zig_decimal(1e-7), "0.0000001");
        assert_eq!(zig_decimal(-0.0), "-0");
        assert_eq!(zig_decimal(f64::NAN), "nan");
        assert_eq!(zig_decimal(f64::INFINITY), "inf");
    }
}
