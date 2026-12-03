//! Random draws on ONE generator of the process: uniform integers and floats, booleans, normal and exponential draws,
//! Poisson and binomial counts, and bulk forms that give the draws n scalar calls would.
//!
//! Ported from `engine/src/random.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_random.zig`. A seeded sequence is the Zig sequence: the generator is Zig 0.15.2's
//! `std.Random.DefaultPrng` -- Xoshiro256++ seeded through SplitMix64 -- with its `int`, `uintLessThan`, `float` and the
//! ziggurat of `floatNorm` and `floatExp` written out here from lib/std/Random*.zig, the ziggurat's tables as Zig
//! computes them at compile time (`ziggurat_tables.rs`), and the log, exp, log1p and lgamma Zig runs (`zmath.rs`).
//! An unseeded process seeds itself from the clock in milliseconds at its first draw, as random.zig does.
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * n_in_range and n_unique_in_range answer the whole text: the bridge writes it into a buffer of 80,000 bytes, which
//!   10,000 wide numbers pass (an index out of bounds stops the host), and writes -2^63 by negating it (an overflow);
//! * where the Zig arithmetic overflows (the span max - min + 1 of n_unique_in_range past i64, the pool's last
//!   increment at max = 2^63 - 1), the call is refused: overflow checks are on and the seam refuses the panic, where
//!   ReleaseSafe stops the host.
//!
//! The Zig's process-wide generator (`var` at file level) is a static `Mutex`, taken back when poisoned; it is held
//! for a whole call, so a bulk draw is n scalar draws in a row.

use crate::ziggurat_tables::{EXP_F, EXP_X, NORM_F, NORM_X};
use crate::zmath;
use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard};

// ---- Zig's std.Random.DefaultPrng ------------------------------------------------------------------------------------

/// std.Random.SplitMix64, which seeds Xoshiro256.
struct SplitMix64 {
    s: u64,
}

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.s = self.s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// std.Random.Xoshiro256 (Xoshiro256++), the DefaultPrng.
struct Xoshiro256 {
    s: [u64; 4],
}

impl Xoshiro256 {
    fn init(seed: u64) -> Xoshiro256 {
        let mut g = SplitMix64 { s: seed };
        Xoshiro256 { s: [g.next(), g.next(), g.next(), g.next()] }
    }

    fn next(&mut self) -> u64 {
        let r = self.s[0].wrapping_add(self.s[3]).rotate_left(23).wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        r
    }

    /// `r.int(u64)`: 8 bytes from one `next()`, read little-endian, which is that `next()` itself.
    fn int_u64(&mut self) -> u64 {
        self.next()
    }

    /// `uintLessThan(u64, ..)`: Lemire's method with its rejection, as Random.zig writes it.
    fn uint_less_than(&mut self, less_than: u64) -> u64 {
        let mut x = self.int_u64();
        let mut m = u128::from(x) * u128::from(less_than);
        let mut l = low64(m);
        if l < less_than {
            let mut t = less_than.wrapping_neg();
            if t >= less_than {
                t -= less_than;
                if t >= less_than {
                    t %= less_than;
                }
            }
            while l < t {
                x = self.int_u64();
                m = u128::from(x) * u128::from(less_than);
                l = low64(m);
            }
        }
        high64(m)
    }

    /// `float(f64)`: 52 random bits of mantissa, the exponent from the leading zeros of the draw (and of further draws
    /// while they are all zero), so every double of [0, 1) can come out.
    fn float(&mut self) -> f64 {
        let rand = self.int_u64();
        let mut rand_lz = u64::from(rand.leading_zeros());
        if rand_lz >= 12 {
            rand_lz = 12;
            loop {
                let addl = u64::from(self.int_u64().leading_zeros());
                rand_lz += addl;
                if addl != 64 {
                    break;
                }
                if rand_lz >= 1022 {
                    rand_lz = 1022;
                    break;
                }
            }
        }
        let mantissa = rand & 0xF_FFFF_FFFF_FFFF;
        let exponent = (1022 - rand_lz) << 52;
        f64::from_bits(exponent | mantissa)
    }
}

fn low64(m: u128) -> u64 {
    u64::try_from(m & u128::from(u64::MAX)).unwrap_or(0)
}

fn high64(m: u128) -> u64 {
    u64::try_from(m >> 64).unwrap_or(0)
}

// ---- the ziggurat (lib/std/Random/ziggurat.zig) ----------------------------------------------------------------------

const NORM_R: f64 = 3.654_152_885_361_008_8;
const EXP_R: f64 = 7.697_117_470_131_049_72;

/// `ziggurat.next_f64` with NormDist (`norm` true, symmetric) or ExpDist.
fn ziggurat(r: &mut Xoshiro256, norm: bool) -> f64 {
    let (xs, fs) = if norm { (&NORM_X, &NORM_F) } else { (&EXP_X, &EXP_F) };
    loop {
        let bits = r.int_u64();
        let i = usize::from(bits.to_le_bytes()[0]);
        let u = if norm {
            f64::from_bits(((0x3ff + 1) << 52) | (bits >> 12)) - 3.0
        } else {
            f64::from_bits((0x3ff << 52) | (bits >> 12)) - (1.0 - f64::EPSILON / 2.0)
        };
        let x = u * f64::from_bits(xs[i]);
        let test_x = if norm { x.abs() } else { x };
        if test_x < f64::from_bits(xs[i + 1]) {
            return x;
        }
        if i == 0 {
            return if norm { norm_zero_case(r, u) } else { EXP_R - zmath::log(r.float()) };
        }
        let fi = f64::from_bits(fs[i]);
        let fi1 = f64::from_bits(fs[i + 1]);
        let pdf = if norm { zmath::exp(-x * x / 2.0) } else { zmath::exp(-x) };
        if fi1 + (fi - fi1) * r.float() < pdf {
            return x;
        }
    }
}

fn norm_zero_case(r: &mut Xoshiro256, u: f64) -> f64 {
    let mut x: f64 = 1.0;
    let mut y: f64 = 0.0;
    while -2.0 * y < x * x {
        x = zmath::log(r.float()) / NORM_R;
        y = zmath::log(r.float());
    }
    if u < 0.0 { x - NORM_R } else { NORM_R - x }
}

// ---- the generator of the process ------------------------------------------------------------------------------------

struct Gen {
    prng: Xoshiro256,
    seeded: bool,
}

static GEN: Mutex<Gen> = Mutex::new(Gen { prng: Xoshiro256 { s: [0; 4] }, seeded: false });

/// The generator, seeded from the clock (milliseconds since 1970, as `std.time.milliTimestamp`) if it never was.
fn generator() -> MutexGuard<'static, Gen> {
    // the state is four integers, whole between two statements, so a poisoned lock is taken back
    let mut g = GEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !g.seeded {
        let ms: i64 = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_millis()).unwrap_or(i64::MAX),
            Err(e) => -i64::try_from(e.duration().as_millis()).unwrap_or(i64::MAX),
        };
        g.prng = Xoshiro256::init(ms.cast_unsigned());
        g.seeded = true;
    }
    g
}

pub fn seed(s: u64) {
    let mut g = GEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    g.prng = Xoshiro256::init(s);
    g.seeded = true;
}

fn int_on(r: &mut Xoshiro256, min: i64, max: i64) -> i64 {
    if min >= max {
        return min;
    }
    // the span is modular on purpose (random.zig): max -% min, read as u64, is the exact span of any i64 pair
    let span: u64 = max.wrapping_sub(min).cast_unsigned();
    if span == u64::MAX {
        // the whole [minInt, maxInt] range
        return r.int_u64().cast_signed();
    }
    // intRangeLessThan(u64, 0, span + 1)
    let v = r.uint_less_than(span + 1);
    min.wrapping_add(v.cast_signed())
}

pub fn int(min: i64, max: i64) -> i64 {
    int_on(&mut generator().prng, min, max)
}

pub fn float(min: f64, max: f64) -> f64 {
    let mut g = generator();
    if min >= max {
        return min;
    }
    let r = g.prng.float();
    min + r * (max - min)
}

pub fn bool_draw(probability: f64) -> i32 {
    let r = generator().prng.float();
    if r < probability { 1 } else { 0 }
}

pub fn gauss(mean: f64, stddev: f64) -> f64 {
    mean + stddev * ziggurat(&mut generator().prng, true)
}

pub fn exp(lambda: f64) -> f64 {
    let mut g = generator();
    if lambda <= 0.0 {
        return 0.0;
    }
    ziggurat(&mut g.prng, false) / lambda
}

/// The bridge's n: 0 or past ten million is no draw.
fn bulk_n(n: usize) -> usize {
    if n == 0 || n > 10_000_000 { 0 } else { n }
}

/// n_gauss: n draws of gauss(mean, stddev), as n scalar calls give them.
pub fn n_gauss(n: usize, mean: f64, stddev: f64) -> Vec<f64> {
    let n = bulk_n(n);
    if n == 0 {
        return Vec::new();
    }
    let mut g = generator();
    (0..n).map(|_| mean + stddev * ziggurat(&mut g.prng, true)).collect()
}

/// n_exp: n draws of exp(lambda); none when lambda <= 0.
pub fn n_exp(n: usize, lambda: f64) -> Vec<f64> {
    let n = bulk_n(n);
    if n == 0 {
        return Vec::new();
    }
    let mut g = generator();
    if lambda <= 0.0 {
        return Vec::new();
    }
    (0..n).map(|_| ziggurat(&mut g.prng, false) / lambda).collect()
}

// ---- Poisson and binomial (MATH-DISCRETE-RANDOM-01) -------------------------------------------------------------------

const POISSON_MAX: f64 = 1e15;
const BINOMIAL_MAX_TRIALS: i64 = 1 << 53;

/// `@intFromFloat` of a whole, finite count inside i64.
fn count_of(kf: f64) -> i64 {
    stz_seam::exact_i64(kf.trunc()).unwrap_or(-1)
}

fn poisson_inversion(r: &mut Xoshiro256, lam: f64) -> i64 {
    let u = r.float();
    let mut p = zmath::exp(-lam);
    let mut cdf = p;
    let mut k: i64 = 0;
    let mut kf: f64 = 0.0;
    while u > cdf {
        k += 1;
        kf += 1.0;
        p *= lam / kf;
        cdf += p;
        // the tail has fallen below one part in 2^53 of the mass: nothing past here can be drawn
        if p == 0.0 {
            break;
        }
    }
    k
}

fn poisson_ptrs(r: &mut Xoshiro256, lam: f64) -> i64 {
    let slam = lam.sqrt();
    let loglam = zmath::log(lam);
    let b = 0.931 + 2.53 * slam;
    let a = -0.059 + 0.02483 * b;
    let invalpha = 1.1239 + 1.1328 / (b - 3.4);
    let vr = 0.9277 - 3.6224 / (b - 2.0);
    loop {
        let u = r.float() - 0.5;
        let v = r.float();
        let us = 0.5 - u.abs();
        let kf = ((2.0 * a / us + b) * u + lam + 0.43).floor();
        if us >= 0.07 && v <= vr {
            return count_of(kf);
        }
        if kf < 0.0 || (us < 0.013 && v > us) {
            continue;
        }
        if zmath::log(v) + zmath::log(invalpha) - zmath::log(a / (us * us) + b)
            <= -lam + kf * loglam - zmath::lgamma(kf + 1.0)
        {
            return count_of(kf);
        }
    }
}

fn poisson_on(r: &mut Xoshiro256, lambda: f64) -> i64 {
    // `!(x >= 0)` rather than `x < 0`: a NaN has no draw either
    if !(lambda >= 0.0) || lambda > POISSON_MAX {
        return -1;
    }
    if lambda == 0.0 {
        return 0;
    }
    if lambda < 10.0 {
        return poisson_inversion(r, lambda);
    }
    poisson_ptrs(r, lambda)
}

pub fn poisson(lambda: f64) -> i64 {
    poisson_on(&mut generator().prng, lambda)
}

/// Zig's `@floatFromInt` of an i64 below 2^53 in magnitude, which is exact: the high half times 2^32 is exact, and
/// the sum of two exact parts of a value below 2^53 is exact.
fn float_of(n: i64) -> f64 {
    let hi = i32::try_from(n >> 32).unwrap_or(0);
    let lo = u32::try_from(n & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

fn binomial_inversion(r: &mut Xoshiro256, n: i64, p: f64) -> i64 {
    let nf = float_of(n);
    let q = 1.0 - p;
    let g = p / q;
    // P(X = 0) = (1-p)^n, through log1p so a tiny p loses nothing
    let mut pk = zmath::exp(nf * zmath::log1p(-p));
    let mut cdf = pk;
    let u = r.float();
    let mut k: i64 = 0;
    while u > cdf {
        if k >= n {
            return n;
        }
        pk *= (nf - float_of(k)) / float_of(k + 1) * g;
        k += 1;
        cdf += pk;
        if pk == 0.0 {
            break;
        }
    }
    k
}

/// the remainder of Stirling's formula for ln(k!): ln(k!) minus ((k + 1/2) ln(k + 1) - (k + 1) + 1/2 ln(2 pi))
fn stirling_tail(k: f64) -> f64 {
    if k <= 9.0 {
        return zmath::lgamma(k + 1.0) - ((k + 0.5) * zmath::log(k + 1.0) - (k + 1.0) + 0.918_938_533_204_672_8);
    }
    let kp1sq = (k + 1.0) * (k + 1.0);
    (1.0 / 12.0 - (1.0 / 360.0 - 1.0 / 1260.0 / kp1sq) / kp1sq) / (k + 1.0)
}

fn binomial_btrs(r: &mut Xoshiro256, n: i64, p: f64) -> i64 {
    let nf = float_of(n);
    let spq = (nf * p * (1.0 - p)).sqrt();
    let b = 1.15 + 2.53 * spq;
    let a = -0.0873 + 0.0248 * b + 0.01 * p;
    let c = nf * p + 0.5;
    let vr = 0.92 - 4.2 / b;
    let rr = p / (1.0 - p);
    let alpha = (2.83 + 5.1 / b) * spq;
    let m = ((nf + 1.0) * p).floor();
    loop {
        let u = r.float() - 0.5;
        let mut v = r.float();
        let us = 0.5 - u.abs();
        let k = ((2.0 * a / us + b) * u + c).floor();
        if k < 0.0 || k > nf {
            continue;
        }
        if us >= 0.07 && v <= vr {
            return count_of(k);
        }
        v = zmath::log(v * alpha / (a / (us * us) + b));
        let ub = (m + 0.5) * zmath::log((m + 1.0) / (rr * (nf - m + 1.0)))
            + (nf + 1.0) * zmath::log((nf - m + 1.0) / (nf - k + 1.0))
            + (k + 0.5) * zmath::log(rr * (nf - k + 1.0) / (k + 1.0))
            + stirling_tail(m)
            + stirling_tail(nf - m)
            - stirling_tail(k)
            - stirling_tail(nf - k);
        if v <= ub {
            return count_of(k);
        }
    }
}

fn binomial_on(r: &mut Xoshiro256, trials: i64, p: f64) -> i64 {
    if !(0..=BINOMIAL_MAX_TRIALS).contains(&trials) || !(p >= 0.0 && p <= 1.0) {
        return -1;
    }
    if trials == 0 || p == 0.0 {
        return 0;
    }
    if p == 1.0 {
        return trials;
    }
    let flip = p > 0.5;
    let pp = if flip { 1.0 - p } else { p };
    let nf = float_of(trials);
    let x = if nf * pp < 30.0 { binomial_inversion(r, trials, pp) } else { binomial_btrs(r, trials, pp) };
    if flip { trials - x } else { x }
}

/// The bridge's `trialsOf`: a trial count as an integer, toward 0; anything with no integer meaning (negative, NaN,
/// past 2^53) becomes -1, which the engine answers -1.
fn trials_of(t: f64) -> i64 {
    if t >= 0.0 && t <= 9_007_199_254_740_992.0 { stz_seam::exact_i64(t.trunc()).unwrap_or(-1) } else { -1 }
}

pub fn binomial(trials: f64, p: f64) -> i64 {
    binomial_on(&mut generator().prng, trials_of(trials), p)
}

/// n_poisson: n draws of poisson(lambda); none for a lambda with no draw.
pub fn n_poisson(n: usize, lambda: f64) -> Vec<i64> {
    let n = bulk_n(n);
    if n == 0 {
        return Vec::new();
    }
    let mut g = generator();
    if !(lambda >= 0.0) || lambda > POISSON_MAX {
        return Vec::new();
    }
    (0..n).map(|_| poisson_on(&mut g.prng, lambda)).collect()
}

/// n_binomial: n draws of binomial(trials, p); none for arguments with no draw.
pub fn n_binomial(n: usize, trials: f64, p: f64) -> Vec<i64> {
    let n = bulk_n(n);
    if n == 0 {
        return Vec::new();
    }
    let trials = trials_of(trials);
    let mut g = generator();
    if !(0..=BINOMIAL_MAX_TRIALS).contains(&trials) || !(p >= 0.0 && p <= 1.0) {
        return Vec::new();
    }
    (0..n).map(|_| binomial_on(&mut g.prng, trials, p)).collect()
}

// ---- n numbers in a range, as a text ----------------------------------------------------------------------------------

fn joined(vals: &[i64]) -> Vec<u8> {
    let mut out = String::new();
    for (i, v) in vals.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&v.to_string());
    }
    out.into_bytes()
}

/// n draws of int(min, max), joined by commas; empty for n of 0 or past 10,000, or min above max.
pub fn n_in_range(n: usize, min: i64, max: i64) -> Vec<u8> {
    if n == 0 || n > 10_000 {
        return Vec::new();
    }
    let mut g = generator();
    if min > max {
        return Vec::new();
    }
    let vals: Vec<i64> = (0..n).map(|_| int_on(&mut g.prng, min, max)).collect();
    joined(&vals)
}

/// n distinct values of [min, max] (at most as many as the range holds), joined by commas: a partial Fisher-Yates
/// draw from the pool when the range holds 10,000 values or fewer, draw-and-skip-duplicates otherwise.
pub fn n_unique_in_range(n: usize, min: i64, max: i64) -> Vec<u8> {
    if n == 0 || n > 10_000 {
        return Vec::new();
    }
    let mut g = generator();
    if min > max {
        return Vec::new();
    }
    // random.zig: `@intCast(max - min + 1)`, in i64 -- an overflow is refused at the seam
    let range: u64 = (max - min + 1).cast_unsigned();
    let actual_n = usize::try_from(range).map_or(n, |r| n.min(r));
    if actual_n == 0 {
        return Vec::new();
    }
    let mut out: Vec<i64> = Vec::with_capacity(actual_n);
    if range <= 10_000 {
        let size = usize::try_from(range).unwrap_or(0);
        let mut pool: Vec<i64> = Vec::with_capacity(size);
        let mut val = min;
        for _ in 0..size {
            pool.push(val);
            val += 1;
        }
        let mut remaining = range;
        for _ in 0..actual_n {
            let idx = usize::try_from(g.prng.uint_less_than(remaining)).unwrap_or(0);
            out.push(pool[idx]);
            remaining -= 1;
            let last = usize::try_from(remaining).unwrap_or(0);
            pool[idx] = pool[last];
        }
        return joined(&out);
    }
    let mut seen: HashSet<i64> = HashSet::with_capacity(actual_n);
    while out.len() < actual_n {
        let candidate = int_on(&mut g.prng, min, max);
        if seen.insert(candidate) {
            out.push(candidate);
        }
    }
    joined(&out)
}

/// An i64 count as the double the bridge's `ring_list_adddouble` sends: exact below 2^53, the counts' range.
pub fn count_to_f64(n: i64) -> f64 {
    float_of(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(v: &[i64]) -> String {
        v.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")
    }

    /// Xoshiro256.zig's own test "sequence": init(0).
    #[test]
    fn xoshiro_answers_zigs_test_vector() {
        let mut r = Xoshiro256::init(0);
        for w in [0x53175d61490b23df_u64, 0x61da6f3dc380d507, 0x5c0fdf91ec9a7bfc, 0x02eebf8c3bbe5e1a, 0x7eca04ebaf4a5eea] {
            assert_eq!(r.next(), w);
        }
    }

    /// Draws of Zig's own std.Random, printed by a Zig program (scratch zigtab/prims.txt), seed 42.
    #[test]
    fn primitives_answer_zigs_draws() {
        let mut r = Xoshiro256::init(42);
        let lt: Vec<u64> = (0..5).map(|_| r.uint_less_than(10)).collect();
        assert_eq!(lt, vec![8, 3, 9, 7, 7]);
    }

    // The seeded values of random_guard.haro, from the independent reimplementation; one test, as the generator is one.
    #[test]
    fn the_guards_seeded_values() {
        seed(42);
        assert_eq!(ints(&(0..8).map(|_| int(1, 10)).collect::<Vec<_>>()), "9,4,10,8,8,6,2,7");
        seed(4242);
        let gs: Vec<String> = (0..5).map(|_| format!("{}", gauss(0.0, 1.0))).collect();
        assert_eq!(gs.join(","), "-0.5933814983490797,-1.4059196142426391,0.45347894047162984,-0.9556950589847792,-1.2221401507816516");
        seed(1234);
        let es: Vec<String> = (0..5).map(|_| format!("{}", exp(2.0))).collect();
        assert_eq!(es.join(","), "0.6759441570880093,0.15313379195031893,1.3138527534920614,0.007765239460271464,0.34217499175590244");
        seed(56);
        assert_eq!(ints(&(0..6).map(|_| poisson(47.5)).collect::<Vec<_>>()), "41,51,44,52,45,48");
        seed(58);
        assert_eq!(ints(&(0..6).map(|_| binomial(4000.0, 0.37)).collect::<Vec<_>>()), "1478,1472,1486,1489,1535,1460");
        seed(59);
        assert_eq!(ints(&(0..5).map(|_| binomial(100.0, 0.8)).collect::<Vec<_>>()), "81,76,89,82,77");
        seed(62);
        assert!(String::from_utf8(n_unique_in_range(20, 1, 1_000_000)).unwrap().starts_with("773723,887517,240829"));
        seed(0);
        assert_eq!(int(i64::MIN, i64::MAX), 5_987_356_902_031_041_503);
        seed(1);
        assert_eq!(n_in_range(10_000, -1_000_000_000_000_000_000, 1_000_000_000_000_000_000).len(), 193_819);
        assert_eq!(n_in_range(1, i64::MIN, i64::MIN), b"-9223372036854775808");
        seed(97);
        assert_eq!(ints(&n_poisson(6, 12.5)), "12,9,7,16,12,12");
        assert_eq!(poisson(-0.5), -1);
        assert_eq!(binomial(f64::NAN, 0.5), -1);
    }
}
