//! STATS-SPLIT-01 part (b): the special functions and distributions (`special.zig`, 17 names), the hypothesis tests
//! (`hypothesis.zig`, 8 names) and the Tukey tier (`eda.zig`, 17 names) -- 42 names. Ported from those files and their
//! part of `ring_bridge_stats.zig` at stzlib 9f08c4dec, function for function, in Zig's order of operations.
//!
//! Zig's std supplies two functions Rust's std does not have, and they are ported here from Zig 0.15.2 so the answers
//! are Zig's: `std.math.gamma` and `std.math.lgamma` (musl's Lanczos, with its factorial table). Every transcendental
//! function is the Zig's own, from `part_e::zmath`: `@exp`, `@log`, `@sin` and `@cos` (compiler_rt's, which the
//! incomplete gamma and beta functions, the gamma function's reflection and the Tukey tier's logarithms call) and
//! `std.math.pow` (the gamma function's half powers and the ladder's re-expression), so an answer is the Zig's to the
//! last bit where the arithmetic around it is.
//!
//! Differences from the Zig column, recorded in the report of STATS-SPLIT-01 (b):
//! * a list item that is not a number is refused (Zig reads it as 0); NaN is refused in the lists the Tukey tier SORTS
//!   (fourths, quartiles, fences, letter values, mad, biweight, trimean, the resistant line's xs, spread-level's
//!   medians), and the ladder refuses any value that is not finite (its residuals are sorted, and inf - inf is NaN):
//!   Zig's sort puts NaN anywhere; where Zig only SELECTS (polish, non-additivity, window medians, 4253H, the line's ys,
//!   the spreads) or compares (smooth, hanning, the tests) NaN is taken, since the selection here is Zig's own, line
//!   for line;
//! * a hypothesis test refuses a value that is not finite, in its lists and in mu: Zig runs the test and answers ok 1
//!   with a p-value of 0 (the NaN statistic's p clamped to 0), the misreading the ok flag exists to stop;
//! * an argument Zig converts with @intFromFloat is a whole number here: a group size, a smoother's kind and end rule,
//!   a window; a fraction is refused (Zig truncates it), and a NaN or a number past the type (Zig stops the host);
//! * the polish's sweep count past 2^64 is refused (Zig stops the host); the table sizes of chi2independence whose
//!   product passes a usize answer the failed result (Zig stops the host).

use crate::lists::{self, Item, Reply};
use crate::numeric::{self, VarianceKind, centered_ss, compensated_sum, f64_of, index_of, sort_asc};
use crate::part_e::zmath;
use std::ffi::c_int;
use stz_seam::{Answer, Args, Refusal, RppVal};

// ---- Zig 0.15.2's std.math: gamma, lgamma -----------------------------------------------------------------------------

/// std.math.gamma's factorial table: gamma(0) is +inf, gamma(n) = (n-1)! to gamma(22).
const INTEGER_RESULT_TABLE: [f64; 23] = [
    f64::INFINITY,
    1.0,
    1.0,
    2.0,
    6.0,
    24.0,
    120.0,
    720.0,
    5040.0,
    40320.0,
    362880.0,
    3628800.0,
    39916800.0,
    479001600.0,
    6227020800.0,
    87178291200.0,
    1307674368000.0,
    20922789888000.0,
    355687428096000.0,
    6402373705728000.0,
    121645100408832000.0,
    2432902008176640000.0,
    51090942171709440000.0,
];

const LANCZOS: f64 = 6.024680040776729583740234375;
const LANCZOS_MINUS_HALF: f64 = LANCZOS - 0.5;

#[allow(clippy::excessive_precision)]
fn lanczos_series(abs: f64) -> f64 {
    const NUMERATOR: [f64; 13] = [
        23531376880.410759688572007674451636754734846804940,
        42919803642.649098768957899047001988850926355848959,
        35711959237.355668049440185451547166705960488635843,
        17921034426.037209699919755754458931112671403265390,
        6039542586.3520280050642916443072979210699388420708,
        1439720407.3117216736632230727949123939715485786772,
        248874557.86205415651146038641322942321632125127801,
        31426415.585400194380614231628318205362874684987640,
        2876370.6289353724412254090516208496135991145378768,
        186056.26539522349504029498971604569928220784236328,
        8071.6720023658162106380029022722506138218516325024,
        210.82427775157934587250973392071336271166969580291,
        2.5066282746310002701649081771338373386264310793408,
    ];
    const DENOMINATOR: [f64; 13] = [
        0.0,
        39916800.0,
        120543840.0,
        150917976.0,
        105258076.0,
        45995730.0,
        13339535.0,
        2637558.0,
        357423.0,
        32670.0,
        1925.0,
        66.0,
        1.0,
    ];
    let (mut num, mut den) = (0.0f64, 0.0f64);
    if abs < 8.0 {
        for i in 0..NUMERATOR.len() {
            num = num * abs + NUMERATOR[NUMERATOR.len() - 1 - i];
            den = den * abs + DENOMINATOR[NUMERATOR.len() - 1 - i];
        }
    } else {
        for i in 0..NUMERATOR.len() {
            num = num / abs + NUMERATOR[i];
            den = den / abs + DENOMINATOR[i];
        }
    }
    num / den
}

/// std.math's sinpi: sin(pi x) for x neither whole nor below 2^-54, through compiler_rt's @sin and @cos.
fn sinpi(x: f64) -> f64 {
    let xmod2 = x.rem_euclid(2.0);
    let t = index_of((4.0 * xmod2).trunc()).unwrap_or(0);
    let n = (t + 1) / 2;
    let y = xmod2 - 0.5 * f64_of(n);
    match n {
        0 | 4 => zmath::sin(std::f64::consts::PI * y),
        1 => zmath::cos(std::f64::consts::PI * y),
        2 => -zmath::sin(std::f64::consts::PI * y),
        _ => -zmath::cos(std::f64::consts::PI * y),
    }
}

/// std.math.gamma(f64, x).
pub fn zig_gamma(x: f64) -> f64 {
    if x == x.trunc() {
        if x < 0.0 {
            return f64::NAN;
        }
        if x == 0.0 {
            return 1.0 / x;
        }
        if x < 23.0
            && let Some(i) = index_of(x)
        {
            return INTEGER_RESULT_TABLE[i];
        }
    }
    if x < -184.0 {
        return if x.rem_euclid(2.0) > 1.0 { -0.0 } else { 0.0 };
    }
    if x > 172.0 {
        return f64::INFINITY;
    }
    let abs = x.abs();
    // 0x1p-54 (the bits 0x3C90_0000_0000_0000; this read 0x03C9_0000_0000_0000, about 1e-290, until the zmath vectors
    // found gamma(1e-17) three ulps from the Zig's)
    if abs < f64::from_bits(0x3C90_0000_0000_0000) {
        return 1.0 / x;
    }
    let base = abs + LANCZOS_MINUS_HALF;
    let exponent = abs - 0.5;
    let e = if abs > LANCZOS_MINUS_HALF { base - abs - LANCZOS_MINUS_HALF } else { base - LANCZOS_MINUS_HALF - abs };
    let correction = LANCZOS * e / base;
    let initial = lanczos_series(abs) * zmath::exp(-base);
    if x < 0.0 {
        let reflected = -std::f64::consts::PI / (abs * sinpi(abs) * initial);
        let corrected = reflected - reflected * correction;
        let half_pow = zmath::pow(base, -0.5 * exponent);
        corrected * half_pow * half_pow
    } else {
        let corrected = initial + initial * correction;
        let half_pow = zmath::pow(base, 0.5 * exponent);
        corrected * half_pow * half_pow
    }
}

/// std.math.lgamma(f64, x): the logarithm of |gamma(x)|.
pub fn zig_lgamma(x: f64) -> f64 {
    if x == x.trunc() {
        if x <= 0.0 {
            return f64::INFINITY;
        }
        if x < 23.0
            && let Some(i) = index_of(x)
        {
            return zmath::log(INTEGER_RESULT_TABLE[i]);
        }
        if x == f64::INFINITY {
            return x;
        }
    }
    let abs = x.abs();
    if abs < f64::from_bits(0x3C90_0000_0000_0000) {
        // 0x1p-54
        return -zmath::log(abs);
    }
    if abs < 128.0 {
        return zmath::log(zig_gamma(x).abs());
    }
    let log_base = zmath::log(abs + LANCZOS_MINUS_HALF) - 1.0;
    let exponent = abs - 0.5;
    let log_series = zmath::log(lanczos_series(abs));
    let initial = exponent * log_base + log_series - LANCZOS;
    if x < 0.0 {
        let reflected = std::f64::consts::PI / (abs * sinpi(abs));
        return zmath::log(reflected.abs()) - initial;
    }
    initial
}

// std.math.pow (with frexp and ldexp) is `zmath::pow`, the one port the whole group calls.

// ---- special.zig ------------------------------------------------------------------------------------------------------

const EPS: f64 = 3.0e-16;
const FPMIN: f64 = 1.0e-300;
const MAXIT: usize = 300;

fn gamma_p_fn(a: f64, x: f64) -> f64 {
    if !(a > 0.0) || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return 0.0;
    }
    if x < a + 1.0 {
        return gamma_series(a, x);
    }
    1.0 - gamma_continued_fraction(a, x)
}

fn gamma_q_fn(a: f64, x: f64) -> f64 {
    if !(a > 0.0) || x < 0.0 {
        return f64::NAN;
    }
    if x == 0.0 {
        return 1.0;
    }
    if x < a + 1.0 {
        return 1.0 - gamma_series(a, x);
    }
    gamma_continued_fraction(a, x)
}

fn gamma_series(a: f64, x: f64) -> f64 {
    let lg = zig_lgamma(a);
    let mut ap = a;
    let mut sum = 1.0 / a;
    let mut del = sum;
    for _ in 0..MAXIT {
        ap += 1.0;
        del *= x / ap;
        sum += del;
        if del.abs() < sum.abs() * EPS {
            break;
        }
    }
    sum * zmath::exp(-x + a * zmath::log(x) - lg)
}

fn gamma_continued_fraction(a: f64, x: f64) -> f64 {
    let lg = zig_lgamma(a);
    let mut b = x + 1.0 - a;
    let mut c = 1.0 / FPMIN;
    let mut d = 1.0 / b;
    let mut h = d;
    for i in 1..=MAXIT {
        let fi = f64_of(i);
        let an = -fi * (fi - a);
        b += 2.0;
        d = an * d + b;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = b + an / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < EPS {
            break;
        }
    }
    zmath::exp(-x + a * zmath::log(x) - lg) * h
}

fn beta_i_fn(a: f64, b: f64, x: f64) -> f64 {
    if !(a > 0.0) || !(b > 0.0) {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let lbeta = zig_lgamma(a + b) - zig_lgamma(a) - zig_lgamma(b);
    let front = zmath::exp(lbeta + a * zmath::log(x) + b * zmath::log(1.0 - x));
    if x < (a + 1.0) / (a + b + 2.0) {
        return front * beta_continued_fraction(a, b, x) / a;
    }
    1.0 - front * beta_continued_fraction(b, a, 1.0 - x) / b
}

fn beta_continued_fraction(a: f64, b: f64, x: f64) -> f64 {
    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0f64;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < FPMIN {
        d = FPMIN;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=MAXIT {
        let fm = f64_of(m);
        let m2 = 2.0 * fm;
        let mut aa = fm * (b - fm) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        h *= d * c;
        aa = -(a + fm) * (qab + fm) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < FPMIN {
            d = FPMIN;
        }
        c = 1.0 + aa / c;
        if c.abs() < FPMIN {
            c = FPMIN;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < EPS {
            break;
        }
    }
    h
}

fn erf_fn(x: f64) -> f64 {
    if x == 0.0 {
        return 0.0;
    }
    if x.is_nan() {
        return x;
    }
    let p = gamma_p_fn(0.5, x * x);
    if x > 0.0 { p } else { -p }
}

fn erfc_fn(x: f64) -> f64 {
    if x.is_nan() {
        return x;
    }
    if x >= 0.0 {
        return gamma_q_fn(0.5, x * x);
    }
    1.0 + gamma_p_fn(0.5, x * x)
}

fn normal_cdf_fn(x: f64) -> f64 {
    0.5 * erfc_fn(-x / std::f64::consts::SQRT_2)
}

fn student_t_cdf(t: f64, df: f64) -> f64 {
    if !(df > 0.0) {
        return f64::NAN;
    }
    let x = df / (df + t * t);
    let half = 0.5 * beta_i_fn(0.5 * df, 0.5, x);
    if t > 0.0 { 1.0 - half } else { half }
}

fn chi2_cdf_fn(x: f64, df: f64) -> f64 {
    if !(df > 0.0) {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    gamma_p_fn(0.5 * df, 0.5 * x)
}

fn f_cdf_fn(x: f64, d1: f64, d2: f64) -> f64 {
    if !(d1 > 0.0) || !(d2 > 0.0) {
        return f64::NAN;
    }
    if x <= 0.0 {
        return 0.0;
    }
    beta_i_fn(0.5 * d1, 0.5 * d2, d1 * x / (d1 * x + d2))
}

/// special.zig's invertCdf: brackets widened (at most 200 times each way), then at most 200 bisections.
fn invert_cdf(cdf: impl Fn(f64) -> f64, p: f64, lo_start: f64, hi_start: f64) -> f64 {
    if !(p > 0.0) || !(p < 1.0) {
        if p == 0.0 {
            return f64::NEG_INFINITY;
        }
        if p == 1.0 {
            return f64::INFINITY;
        }
        return f64::NAN;
    }
    let (mut lo, mut hi) = (lo_start, hi_start);
    let mut widen = 0;
    while cdf(lo) > p && widen < 200 {
        hi = lo;
        lo = lo * 2.0 - 1.0;
        widen += 1;
    }
    widen = 0;
    while cdf(hi) < p && widen < 200 {
        lo = hi;
        hi = hi * 2.0 + 1.0;
        widen += 1;
    }
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if mid == lo || mid == hi {
            break;
        }
        if cdf(mid) < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

fn normal_quantile_fn(p: f64) -> f64 {
    invert_cdf(normal_cdf_fn, p, -8.0, 8.0)
}

fn t_quantile_fn(p: f64, df: f64) -> f64 {
    if !(df > 0.0) {
        return f64::NAN;
    }
    invert_cdf(|t| student_t_cdf(t, df), p, -100.0, 100.0)
}

fn chi2_quantile_fn(p: f64, df: f64) -> f64 {
    if !(df > 0.0) {
        return f64::NAN;
    }
    invert_cdf(|x| chi2_cdf_fn(x, df), p, 0.0, 2.0 * df + 20.0)
}

fn f_quantile_fn(p: f64, d1: f64, d2: f64) -> f64 {
    if !(d1 > 0.0) || !(d2 > 0.0) {
        return f64::NAN;
    }
    invert_cdf(|x| f_cdf_fn(x, d1, d2), p, 0.0, 100.0)
}

fn critical_value_fn(level_pct: f64, df: f64) -> f64 {
    let alpha = 1.0 - level_pct / 100.0;
    let p = 1.0 - alpha / 2.0;
    if df > 0.0 {
        return t_quantile_fn(p, df);
    }
    normal_quantile_fn(p)
}

// ---- the declared names of special.zig ---------------------------------------------------------------------------------

pub fn erf(x: f64) -> Result<f64, String> {
    Ok(erf_fn(x))
}

pub fn erfc(x: f64) -> Result<f64, String> {
    Ok(erfc_fn(x))
}

/// special.stz_special_lgamma: Zig's std.math.lgamma
pub fn lgamma(x: f64) -> Result<f64, String> {
    Ok(zig_lgamma(x))
}

/// special.stz_special_tgamma: Zig's std.math.gamma
pub fn gamma(x: f64) -> Result<f64, String> {
    Ok(zig_gamma(x))
}

pub fn gamma_p(a: f64, x: f64) -> Result<f64, String> {
    Ok(gamma_p_fn(a, x))
}

/// P(X >= k), X ~ Binomial(n, q): 1 when k <= 0, 0 when k > n, else I_q(k, n - k + 1) -- the bridge's own arithmetic
pub fn binomial_upper_tail(k: f64, n: f64, q: f64) -> Result<f64, String> {
    if k <= 0.0 {
        return Ok(1.0);
    }
    if k > n {
        return Ok(0.0);
    }
    Ok(beta_i_fn(k, n - k + 1.0, q))
}

pub fn gamma_q(a: f64, x: f64) -> Result<f64, String> {
    Ok(gamma_q_fn(a, x))
}

pub fn beta_i(a: f64, b: f64, x: f64) -> Result<f64, String> {
    Ok(beta_i_fn(a, b, x))
}

pub fn normal_cdf(x: f64) -> Result<f64, String> {
    Ok(normal_cdf_fn(x))
}

pub fn normal_quantile(p: f64) -> Result<f64, String> {
    Ok(normal_quantile_fn(p))
}

pub fn t_cdf(t: f64, df: f64) -> Result<f64, String> {
    Ok(student_t_cdf(t, df))
}

pub fn t_quantile(p: f64, df: f64) -> Result<f64, String> {
    Ok(t_quantile_fn(p, df))
}

pub fn chi2_cdf(x: f64, df: f64) -> Result<f64, String> {
    Ok(chi2_cdf_fn(x, df))
}

pub fn chi2_quantile(p: f64, df: f64) -> Result<f64, String> {
    Ok(chi2_quantile_fn(p, df))
}

pub fn f_cdf(x: f64, d1: f64, d2: f64) -> Result<f64, String> {
    Ok(f_cdf_fn(x, d1, d2))
}

pub fn f_quantile(p: f64, d1: f64, d2: f64) -> Result<f64, String> {
    Ok(f_quantile_fn(p, d1, d2))
}

/// The two-sided critical value for a level given in percent (95, not 0.95): t when df > 0, else the normal one
pub fn critical_value(level_pct: f64, df: f64) -> Result<f64, String> {
    Ok(critical_value_fn(level_pct, df))
}

// ---- hypothesis.zig ---------------------------------------------------------------------------------------------------

/// hypothesis.zig's TestResult: [statistic, df, p_value, effect_size, n, ok]; all 0 when no test was run.
#[derive(Clone, Copy)]
struct TestResult {
    statistic: f64,
    df: f64,
    p_value: f64,
    effect_size: f64,
    n: f64,
    ok: bool,
}

const FAILED: TestResult = TestResult { statistic: 0.0, df: 0.0, p_value: 0.0, effect_size: 0.0, n: 0.0, ok: false };

impl TestResult {
    fn reply(self) -> Reply {
        let ok = if self.ok { 1.0 } else { 0.0 };
        Reply::numbers([self.statistic, self.df, self.p_value, self.effect_size, self.n, ok])
    }
}

fn two_sided_t(t: f64, df: f64) -> f64 {
    if !(df > 0.0) {
        return f64::NAN;
    }
    let upper = 1.0 - student_t_cdf(t.abs(), df);
    let p = 2.0 * upper;
    p.max(0.0).min(1.0)
}

fn t_test_one_sample_fn(data: &[f64], mu0: f64) -> TestResult {
    let n = data.len();
    if n < 2 {
        return FAILED;
    }
    let mean = compensated_sum(data) / f64_of(n);
    let variance = numeric::variance_of(data, VarianceKind::Sample);
    if variance <= 0.0 {
        return FAILED;
    }
    let sd = variance.sqrt();
    let nf = f64_of(n);
    let t = (mean - mu0) / (sd / nf.sqrt());
    let df = nf - 1.0;
    TestResult { statistic: t, df, p_value: two_sided_t(t, df), effect_size: (mean - mu0) / sd, n: nf, ok: true }
}

fn t_test_welch_fn(a: &[f64], b: &[f64]) -> TestResult {
    let (na, nb) = (a.len(), b.len());
    if na < 2 || nb < 2 {
        return FAILED;
    }
    let (naf, nbf) = (f64_of(na), f64_of(nb));
    let ma = compensated_sum(a) / naf;
    let mb = compensated_sum(b) / nbf;
    let va = numeric::variance_of(a, VarianceKind::Sample);
    let vb = numeric::variance_of(b, VarianceKind::Sample);
    let sa = va / naf;
    let sb = vb / nbf;
    if sa + sb <= 0.0 {
        return FAILED;
    }
    let t = (ma - mb) / (sa + sb).sqrt();
    let denom = (sa * sa) / (naf - 1.0) + (sb * sb) / (nbf - 1.0);
    let df = if denom > 0.0 { (sa + sb) * (sa + sb) / denom } else { naf + nbf - 2.0 };
    let pooled = (((naf - 1.0) * va + (nbf - 1.0) * vb) / (naf + nbf - 2.0)).sqrt();
    TestResult {
        statistic: t,
        df,
        p_value: two_sided_t(t, df),
        effect_size: if pooled > 0.0 { (ma - mb) / pooled } else { 0.0 },
        n: naf + nbf,
        ok: true,
    }
}

fn t_test_student_fn(a: &[f64], b: &[f64]) -> TestResult {
    let (na, nb) = (a.len(), b.len());
    if na < 2 || nb < 2 {
        return FAILED;
    }
    let (naf, nbf) = (f64_of(na), f64_of(nb));
    let ma = compensated_sum(a) / naf;
    let mb = compensated_sum(b) / nbf;
    let va = numeric::variance_of(a, VarianceKind::Sample);
    let vb = numeric::variance_of(b, VarianceKind::Sample);
    let df = naf + nbf - 2.0;
    let pooled_var = ((naf - 1.0) * va + (nbf - 1.0) * vb) / df;
    if pooled_var <= 0.0 {
        return FAILED;
    }
    let t = (ma - mb) / (pooled_var * (1.0 / naf + 1.0 / nbf)).sqrt();
    TestResult {
        statistic: t,
        df,
        p_value: two_sided_t(t, df),
        effect_size: (ma - mb) / pooled_var.sqrt(),
        n: naf + nbf,
        ok: true,
    }
}

fn t_test_paired_fn(a: &[f64], b: &[f64]) -> TestResult {
    if a.len() != b.len() || a.len() < 2 {
        return FAILED;
    }
    let d: Vec<f64> = a.iter().zip(b).map(|(x, y)| x - y).collect();
    t_test_one_sample_fn(&d, 0.0)
}

fn chi2_gof_fn(observed: &[f64], expected: &[f64]) -> TestResult {
    if observed.len() != expected.len() || observed.len() < 2 {
        return FAILED;
    }
    let (mut chi2, mut total) = (0.0f64, 0.0f64);
    for (&o, &e) in observed.iter().zip(expected) {
        if !(e > 0.0) {
            return FAILED;
        }
        let d = o - e;
        chi2 += d * d / e;
        total += o;
    }
    let df = f64_of(observed.len()) - 1.0;
    if total <= 0.0 {
        return FAILED;
    }
    TestResult {
        statistic: chi2,
        df,
        p_value: 1.0 - chi2_cdf_fn(chi2, df),
        effect_size: (chi2 / total).sqrt(),
        n: total,
        ok: true,
    }
}

fn chi2_independence_fn(table: &[f64], rows: usize, cols: usize) -> TestResult {
    if rows < 2 || cols < 2 || rows.checked_mul(cols).is_none_or(|rc| table.len() < rc) {
        return FAILED;
    }
    let mut rowsum = vec![0.0f64; rows];
    let mut colsum = vec![0.0f64; cols];
    let mut total = 0.0f64;
    for i in 0..rows {
        for j in 0..cols {
            let v = table[i * cols + j];
            if v < 0.0 {
                return FAILED;
            }
            rowsum[i] += v;
            colsum[j] += v;
            total += v;
        }
    }
    if total <= 0.0 {
        return FAILED;
    }
    let mut chi2 = 0.0f64;
    for i in 0..rows {
        for j in 0..cols {
            let e = rowsum[i] * colsum[j] / total;
            if !(e > 0.0) {
                return FAILED;
            }
            let d = table[i * cols + j] - e;
            chi2 += d * d / e;
        }
    }
    let df = f64_of((rows - 1) * (cols - 1));
    let k = f64_of((rows - 1).min(cols - 1));
    TestResult {
        statistic: chi2,
        df,
        p_value: 1.0 - chi2_cdf_fn(chi2, df),
        effect_size: (chi2 / (total * k)).sqrt(),
        n: total,
        ok: true,
    }
}

fn anova_fn(groups: &[f64], sizes: &[usize]) -> TestResult {
    let k = sizes.len();
    if k < 2 {
        return FAILED;
    }
    let mut n_total: usize = 0;
    for &s in sizes {
        if s < 1 {
            return FAILED;
        }
        let Some(t) = n_total.checked_add(s) else {
            return FAILED;
        };
        n_total = t;
    }
    if groups.len() < n_total || n_total <= k {
        return FAILED;
    }
    let mut total = 0.0f64;
    for &v in &groups[..n_total] {
        total += v;
    }
    let grand = total / f64_of(n_total);
    let (mut ss_between, mut ss_within) = (0.0f64, 0.0f64);
    let mut off = 0;
    for &s in sizes {
        let g = &groups[off..off + s];
        let sf = f64_of(s);
        let gm = compensated_sum(g) / sf;
        let d = gm - grand;
        ss_between += sf * d * d;
        ss_within += centered_ss(g, gm);
        off += s;
    }
    let df_between = f64_of(k) - 1.0;
    let df_within = f64_of(n_total - k);
    if !(ss_within > 0.0) {
        return FAILED;
    }
    let f = (ss_between / df_between) / (ss_within / df_within);
    let ss_total = ss_between + ss_within;
    TestResult {
        statistic: f,
        df: df_between,
        p_value: 1.0 - f_cdf_fn(f, df_between, df_within),
        effect_size: if ss_total > 0.0 { ss_between / ss_total } else { 0.0 },
        n: f64_of(n_total),
        ok: true,
    }
}

fn correlation_test_fn(a: &[f64], b: &[f64]) -> TestResult {
    let n = a.len();
    if n != b.len() || n < 3 {
        return FAILED;
    }
    let nf = f64_of(n);
    let ma = compensated_sum(a) / nf;
    let mb = compensated_sum(b) / nf;
    let mut sxy = 0.0f64;
    for (x, y) in a.iter().zip(b) {
        sxy += (x - ma) * (y - mb);
    }
    let sxx = centered_ss(a, ma);
    let syy = centered_ss(b, mb);
    if !(sxx > 0.0) || !(syy > 0.0) {
        return FAILED;
    }
    let r = sxy / (sxx * syy).sqrt();
    if r.abs() >= 1.0 {
        return TestResult { statistic: f64::INFINITY, df: nf - 2.0, p_value: 0.0, effect_size: r, n: nf, ok: true };
    }
    let df = nf - 2.0;
    let t = r * (df / (1.0 - r * r)).sqrt();
    TestResult { statistic: t, df, p_value: two_sided_t(t, df), effect_size: r, n: nf, ok: true }
}

// ---- eda.zig: order statistics ----------------------------------------------------------------------------------------

fn median_sorted(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        return sorted[n / 2];
    }
    (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
}

/// The value at a Tukey depth counted from the low end: a half-integer depth averages its two neighbours.
fn at_depth(sorted: &[f64], depth: f64) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    let lo_f = depth.floor();
    let lo = index_of(lo_f).unwrap_or(0).clamp(1, n);
    let frac = depth - lo_f;
    if frac == 0.0 || lo >= n {
        return sorted[lo - 1];
    }
    (sorted[lo - 1] + sorted[lo]) / 2.0
}

fn median_depth(n: usize) -> f64 {
    (f64_of(n) + 1.0) / 2.0
}

fn hinge_depth(n: usize) -> f64 {
    (median_depth(n).floor() + 1.0) / 2.0
}

fn fourths(sorted: &[f64]) -> (f64, f64) {
    let n = sorted.len();
    if n == 0 {
        return (0.0, 0.0);
    }
    let d = hinge_depth(n);
    (at_depth(sorted, d), at_depth(sorted, f64_of(n) + 1.0 - d))
}

fn fourth_spread(sorted: &[f64]) -> f64 {
    let (lo, hi) = fourths(sorted);
    hi - lo
}

fn percentile_quartiles(sorted: &[f64]) -> (f64, f64) {
    (numeric::percentile(sorted, 25.0), numeric::percentile(sorted, 75.0))
}

/// eda.zig's letterValues: M, then each depth (floor(d) + 1) / 2, until the depth reaches 1 or `levels` (at most 32).
fn letter_values(sorted: &[f64], levels: usize) -> Vec<[f64; 5]> {
    let n = sorted.len();
    let mut out = Vec::new();
    if n == 0 || levels == 0 {
        return out;
    }
    let n_f = f64_of(n);
    let mut d = median_depth(n);
    while out.len() < levels && out.len() < 32 {
        let lo = at_depth(sorted, d);
        let hi = at_depth(sorted, n_f + 1.0 - d);
        out.push([d, lo, hi, (lo + hi) / 2.0, hi - lo]);
        if d <= 1.0 {
            break;
        }
        d = (d.floor() + 1.0) / 2.0;
    }
    out
}

fn trimean(sorted: &[f64]) -> f64 {
    let (lo, hi) = fourths(sorted);
    (lo + 2.0 * median_sorted(sorted) + hi) / 4.0
}

fn mad(data: &[f64]) -> f64 {
    let n = data.len();
    if n == 0 {
        return 0.0;
    }
    let mut s1 = data.to_vec();
    sort_asc(&mut s1);
    let m = median_sorted(&s1);
    let mut s2: Vec<f64> = data.iter().map(|v| (v - m).abs()).collect();
    sort_asc(&mut s2);
    median_sorted(&s2)
}

fn biweight_midvariance(data: &[f64], c: f64) -> f64 {
    let n = data.len();
    if n == 0 {
        return 0.0;
    }
    let mut s1 = data.to_vec();
    sort_asc(&mut s1);
    let m = median_sorted(&s1);
    let d = mad(data);
    if d == 0.0 {
        return 0.0;
    }
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for &v in data {
        let u = (v - m) / (c * d);
        if u.abs() < 1.0 {
            let w = 1.0 - u * u;
            num += (v - m) * (v - m) * w * w * w * w;
            den += w * (1.0 - 5.0 * u * u);
        }
    }
    if den == 0.0 {
        return 0.0;
    }
    f64_of(n) * num / (den * den)
}

/// eda.zig's selectKth, line for line: the k-th smallest (0-based), the slice rearranged in place.
fn select_kth(a: &mut [f64], k: usize) -> f64 {
    let mut lo = 0usize;
    let mut hi = a.len() - 1;
    while lo < hi {
        let pivot = a[(lo + hi) / 2];
        let mut i = lo;
        let mut j = hi;
        while i <= j {
            while a[i] < pivot {
                i += 1;
            }
            while a[j] > pivot {
                if j == 0 {
                    break;
                }
                j -= 1;
            }
            if i <= j {
                a.swap(i, j);
                i += 1;
                if j == 0 {
                    break;
                }
                j -= 1;
            }
        }
        if k <= j {
            hi = j;
        } else if k >= i {
            lo = i;
        } else {
            break;
        }
    }
    a[k]
}

/// eda.zig's medianSelect: R's median by selection, the slice rearranged.
fn median_select(a: &mut [f64]) -> f64 {
    let n = a.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        return select_kth(a, n / 2);
    }
    let hi = select_kth(a, n / 2);
    let mut lo = a[0];
    for &v in &a[..n / 2] {
        if v > lo {
            lo = v;
        }
    }
    (lo + hi) / 2.0
}

fn median_of(values: &[f64]) -> f64 {
    let mut s = values.to_vec();
    median_select(&mut s)
}

struct PolishResult {
    common: f64,
    iterations: usize,
    converged: bool,
}

/// eda.zig's medianPolish2D, R's medpolish: z holds the data and receives the residuals.
fn median_polish(z: &mut [f64], rows: usize, cols: usize, row: &mut [f64], col: &mut [f64], eps: f64, max_iter: usize) -> PolishResult {
    let mut res = PolishResult { common: 0.0, iterations: 0, converged: false };
    if rows == 0 || cols == 0 || z.len() < rows * cols {
        return res;
    }
    row[..rows].fill(0.0);
    col[..cols].fill(0.0);
    let mut oldsum = 0.0f64;
    let mut it = 0usize;
    let mut column = vec![0.0f64; rows];
    while it < max_iter {
        it += 1;
        for i in 0..rows {
            let line = &mut z[i * cols..(i + 1) * cols];
            let md = median_of(line);
            for v in line.iter_mut() {
                *v -= md;
            }
            row[i] += md;
        }
        let cdel = median_of(&col[..cols]);
        for v in col[..cols].iter_mut() {
            *v -= cdel;
        }
        res.common += cdel;
        for j in 0..cols {
            for k in 0..rows {
                column[k] = z[k * cols + j];
            }
            let md = median_select(&mut column);
            for k in 0..rows {
                z[k * cols + j] -= md;
            }
            col[j] += md;
        }
        let rdel = median_of(&row[..rows]);
        for v in row[..rows].iter_mut() {
            *v -= rdel;
        }
        res.common += rdel;
        let mut newsum = 0.0f64;
        for v in &z[..rows * cols] {
            newsum += v.abs();
        }
        res.iterations = it;
        if newsum == 0.0 || (newsum - oldsum).abs() < eps * newsum {
            res.converged = true;
            break;
        }
        oldsum = newsum;
    }
    res
}

struct Line {
    slope: f64,
    intercept: f64,
    iterations: usize,
}

/// eda.zig's resistantLine: Tukey's three-group line, then `iters` passes on the residuals.
fn resistant_line(x: &[f64], y: &[f64], iters: usize) -> Line {
    let n = x.len();
    let mut line = Line { slope: 0.0, intercept: 0.0, iterations: 0 };
    if n < 3 || y.len() < n {
        return line;
    }
    let mut idx: Vec<usize> = (0..n).collect();
    idx.sort_by(|&a, &b| x[a].partial_cmp(&x[b]).unwrap_or(std::cmp::Ordering::Equal));
    let g = n / 3;
    let xs: Vec<f64> = idx.iter().map(|&k| x[k]).collect();
    let mut resid: Vec<f64> = idx.iter().map(|&k| y[k]).collect();
    let xl = median_of(&xs[..g]);
    let xr = median_of(&xs[n - g..]);
    if xr == xl {
        return line;
    }
    let mut pass = 0;
    while pass < iters + 1 {
        let yl = median_of(&resid[..g]);
        let yr = median_of(&resid[n - g..]);
        let b = (yr - yl) / (xr - xl);
        for (r, xv) in resid.iter_mut().zip(&xs) {
            *r -= b * xv;
        }
        let a = median_of(&resid);
        for r in resid.iter_mut() {
            *r -= a;
        }
        line.slope += b;
        line.intercept += a;
        line.iterations = pass;
        if b == 0.0 && a == 0.0 {
            break;
        }
        pass += 1;
    }
    line
}

struct SlopeResult {
    slope: f64,
    intercept: f64,
    power: f64,
    ok: bool,
}

const NO_SLOPE: SlopeResult = SlopeResult { slope: 0.0, intercept: 0.0, power: 1.0, ok: false };

fn least_squares(x: &[f64], y: &[f64]) -> SlopeResult {
    let n = x.len();
    if n < 2 || y.len() < n {
        return NO_SLOPE;
    }
    let (mut sx, mut sy) = (0.0f64, 0.0f64);
    for i in 0..n {
        sx += x[i];
        sy += y[i];
    }
    let n_f = f64_of(n);
    let mx = sx / n_f;
    let my = sy / n_f;
    let (mut sxx, mut sxy) = (0.0f64, 0.0f64);
    for i in 0..n {
        sxx += (x[i] - mx) * (x[i] - mx);
        sxy += (x[i] - mx) * (y[i] - my);
    }
    if sxx == 0.0 {
        return NO_SLOPE;
    }
    let slope = sxy / sxx;
    SlopeResult { slope, intercept: my - slope * mx, power: 1.0 - slope, ok: true }
}

fn spread_level(medians: &[f64], spreads: &[f64]) -> SlopeResult {
    let n = medians.len();
    if n < 2 || spreads.len() < n {
        return NO_SLOPE;
    }
    let mut lx = vec![0.0f64; n];
    let mut ly = vec![0.0f64; n];
    for i in 0..n {
        if medians[i] <= 0.0 || spreads[i] <= 0.0 {
            return NO_SLOPE;
        }
        lx[i] = zmath::log(medians[i]);
        ly[i] = zmath::log(spreads[i]);
    }
    let (slope, intercept);
    if n == 2 {
        if lx[1] == lx[0] {
            return NO_SLOPE;
        }
        slope = (ly[1] - ly[0]) / (lx[1] - lx[0]);
        intercept = ly[0] - slope * lx[0];
    } else {
        let l = resistant_line(&lx, &ly, 5);
        if l.iterations == 0 && l.slope == 0.0 && l.intercept == 0.0 {
            let ls = least_squares(&lx, &ly);
            if !ls.ok {
                return NO_SLOPE;
            }
            slope = ls.slope;
            intercept = ls.intercept;
        } else {
            slope = l.slope;
            intercept = l.intercept;
        }
    }
    SlopeResult { slope, intercept, power: 1.0 - slope, ok: true }
}

fn non_additivity_slope(common: f64, row: &[f64], col: &[f64], residuals: &[f64]) -> SlopeResult {
    let n = row.len() * col.len();
    if residuals.len() < n || common == 0.0 {
        return NO_SLOPE;
    }
    let mut cv = vec![0.0f64; n];
    for (i, ri) in row.iter().enumerate() {
        for (j, cj) in col.iter().enumerate() {
            cv[i * col.len() + j] = ri * cj / common;
        }
    }
    least_squares(&cv, &residuals[..n])
}

/// One rung of the ladder applied to a value: x^p, log for 0; None for a value not positive under a log or a power
/// other than 1 and 2.
fn reexpress(v: f64, power: f64) -> Option<f64> {
    if power == 1.0 {
        return Some(v);
    }
    if power == 0.0 {
        if v <= 0.0 {
            return None;
        }
        return Some(zmath::log(v));
    }
    if power == 2.0 {
        return Some(v * v);
    }
    if v <= 0.0 {
        return None;
    }
    Some(zmath::pow(v, power))
}

/// eda.zig's evaluateLadder: each power applied to the table, polished (0.01, 10 sweeps), scored by the non-additivity
/// slope and the fourth-spread of the residuals: [power, slope, residual scale, ok] per rung.
fn evaluate_ladder(data: &[f64], rows: usize, cols: usize, powers: &[f64]) -> Vec<[f64; 4]> {
    let n = rows * cols;
    let mut out = Vec::new();
    if n == 0 || data.len() < n {
        return out;
    }
    let mut row = vec![0.0f64; rows];
    let mut col = vec![0.0f64; cols];
    for &pw in powers {
        let z: Option<Vec<f64>> = data[..n].iter().map(|&v| reexpress(v, pw)).collect();
        let Some(mut z) = z else {
            out.push([pw, 0.0, 0.0, 0.0]);
            continue;
        };
        let pr = median_polish(&mut z, rows, cols, &mut row, &mut col, 0.01, 10);
        let sl = non_additivity_slope(pr.common, &row, &col, &z);
        let mut cv = z.clone();
        sort_asc(&mut cv);
        let scale = fourth_spread(&cv);
        out.push([pw, sl.slope, scale, if sl.ok { 1.0 } else { 0.0 }]);
    }
    out
}

// ---- eda.zig: the smoothers, R's smooth.c line for line ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum EndRule {
    None,
    Copy,
    Tukey,
}

fn med3(u: f64, v: f64, w: f64) -> f64 {
    if (u <= v && v <= w) || (u >= v && v >= w) {
        return v;
    }
    if (u <= w && w <= v) || (u >= w && w >= v) {
        return w;
    }
    u
}

fn imed3(u: f64, v: f64, w: f64) -> i32 {
    if (u <= v && v <= w) || (u >= v && v >= w) {
        return 0;
    }
    if (u <= w && w <= v) || (u >= w && w >= v) {
        return 1;
    }
    -1
}

fn sm_end_rule(x: &[f64], y: &mut [f64], end_rule: EndRule, chg: &mut bool) {
    let n = x.len();
    match end_rule {
        EndRule::None => {}
        EndRule::Copy => {
            y[0] = x[0];
            y[n - 1] = x[n - 1];
        }
        EndRule::Tukey => {
            y[0] = med3(3.0 * y[1] - 2.0 * y[2], x[0], y[1]);
            *chg = *chg || (y[0] != x[0]);
            y[n - 1] = med3(y[n - 2], x[n - 1], 3.0 * y[n - 2] - 2.0 * y[n - 3]);
            *chg = *chg || (y[n - 1] != x[n - 1]);
        }
    }
}

fn sm3(x: &[f64], y: &mut [f64], end_rule: EndRule) -> bool {
    let n = x.len();
    let mut chg = false;
    if n <= 2 {
        y[..n].copy_from_slice(x);
        return false;
    }
    for i in 1..n - 1 {
        let j = imed3(x[i - 1], x[i], x[i + 1]);
        y[i] = if j < 0 {
            x[i - 1]
        } else if j > 0 {
            x[i + 1]
        } else {
            x[i]
        };
        chg = chg || (j != 0);
    }
    sm_end_rule(x, y, end_rule, &mut chg);
    chg
}

fn sm3r(x: &[f64], y: &mut [f64], z: &mut [f64], end_rule: EndRule) -> usize {
    let n = x.len();
    let mut chg = sm3(x, y, EndRule::Copy);
    let mut iter = usize::from(chg);
    while chg {
        chg = sm3(y, z, EndRule::None);
        if chg {
            iter += 1;
            for i in 1..n - 1 {
                y[i] = z[i];
            }
        }
    }
    if n > 2 {
        sm_end_rule(x, y, end_rule, &mut chg);
    }
    if iter != 0 { iter } else { usize::from(chg) }
}

fn sptest(x: &[f64], i: usize) -> bool {
    if x[i] != x[i + 1] {
        return false;
    }
    if (x[i - 1] <= x[i] && x[i + 1] <= x[i + 2]) || (x[i - 1] >= x[i] && x[i + 1] >= x[i + 2]) {
        return false;
    }
    true
}

fn sm_split3(x: &[f64], y: &mut [f64], do_ends: bool) -> bool {
    let n = x.len();
    let mut chg = false;
    y[..n].copy_from_slice(x);
    if n <= 4 {
        return false;
    }
    if do_ends && sptest(x, 1) {
        chg = true;
        y[1] = x[0];
        y[2] = med3(x[2], x[3], 3.0 * x[3] - 2.0 * x[4]);
    }
    let mut i = 2;
    while i < n - 3 {
        if sptest(x, i) {
            let mut j = imed3(x[i], x[i - 1], 3.0 * x[i - 1] - 2.0 * x[i - 2]);
            if -1 < j {
                y[i] = if j == 0 { x[i - 1] } else { 3.0 * x[i - 1] - 2.0 * x[i - 2] };
                chg = y[i] != x[i];
            }
            j = imed3(x[i + 1], x[i + 2], 3.0 * x[i + 2] - 2.0 * x[i + 3]);
            if -1 < j {
                y[i + 1] = if j == 0 { x[i + 2] } else { 3.0 * x[i + 2] - 2.0 * x[i + 3] };
                chg = y[i + 1] != x[i + 1];
            }
        }
        i += 1;
    }
    if do_ends && sptest(x, n - 3) {
        chg = true;
        y[n - 2] = x[n - 1];
        y[n - 3] = med3(x[n - 3], x[n - 4], 3.0 * x[n - 4] - 2.0 * x[n - 5]);
    }
    chg
}

fn sm3rs3r(x: &[f64], y: &mut [f64], end_rule: EndRule, split_ends: bool) -> usize {
    let n = x.len();
    let (mut z, mut w) = (vec![0.0f64; n], vec![0.0f64; n]);
    let mut iter = sm3r(x, y, &mut z, end_rule);
    let chg = sm_split3(y, &mut z, split_ends);
    if chg {
        iter += sm3r(&z, y, &mut w, end_rule);
    }
    iter + usize::from(chg)
}

fn sm3rss(x: &[f64], y: &mut [f64], end_rule: EndRule, split_ends: bool) -> usize {
    let n = x.len();
    let mut z = vec![0.0f64; n];
    let iter = sm3r(x, y, &mut z, end_rule);
    let chg = sm_split3(y, &mut z, split_ends);
    if chg {
        sm_split3(&z, y, split_ends);
    }
    iter + usize::from(chg)
}

fn sm3rsr(x: &[f64], y: &mut [f64], end_rule: EndRule, split_ends: bool) -> usize {
    let n = x.len();
    let (mut z, mut w) = (vec![0.0f64; n], vec![0.0f64; n]);
    let mut iter = sm3r(x, y, &mut z, end_rule);
    loop {
        iter += 1;
        let mut chg = sm_split3(y, &mut z, split_ends);
        let ch2 = sm3r(&z, y, &mut w, end_rule) != 0;
        chg = chg || ch2;
        if !chg {
            break;
        }
        if iter > 2 * n {
            break;
        }
        for i in 0..n {
            z[i] = x[i] - y[i];
        }
    }
    iter
}

/// R's smooth(x, kind, endrule, do.ends), kinds 0 to 5: 3, 3R, S, 3RSS, 3RS3R, 3RSR.
fn smooth(x: &[f64], kind: i64, end_rule: EndRule, do_ends: bool, out: &mut [f64]) {
    let n = x.len();
    // R's smooth.R: the 3RS kinds split the ends when do.ends is FALSE
    let split_ends = if (3..=5).contains(&kind) { !do_ends } else { do_ends };
    match kind {
        0 => {
            sm3(x, out, end_rule);
        }
        1 => {
            let mut z = vec![0.0f64; n];
            sm3r(x, out, &mut z, end_rule);
        }
        2 => {
            sm_split3(x, out, split_ends);
        }
        3 => {
            sm3rss(x, out, end_rule, split_ends);
        }
        4 => {
            sm3rs3r(x, out, end_rule, split_ends);
        }
        _ => {
            sm3rsr(x, out, end_rule, split_ends);
        }
    }
}

/// Twicing as R's twiceit: the same smoother on the rough, added back.
fn smooth_twice(x: &[f64], kind: i64, end_rule: EndRule, do_ends: bool, out: &mut [f64]) {
    let n = x.len();
    smooth(x, kind, end_rule, do_ends, out);
    let rough: Vec<f64> = (0..n).map(|i| x[i] - out[i]).collect();
    let mut sr = vec![0.0f64; n];
    smooth(&rough, kind, end_rule, do_ends, &mut sr);
    for i in 0..n {
        out[i] += sr[i];
    }
}

fn hanning(x: &[f64]) -> Vec<f64> {
    let n = x.len();
    let mut out = x.to_vec();
    if n < 3 {
        return out;
    }
    for i in 1..n - 1 {
        out[i] = 0.25 * x[i - 1] + 0.5 * x[i] + 0.25 * x[i + 1];
    }
    out
}

/// The medians of every window of k, n - k + 1 of them; an even k averages the middle two.
fn window_medians(x: &[f64], k: usize) -> Vec<f64> {
    let n = x.len();
    if k == 0 || k > n {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n - k + 1);
    let mut win = vec![0.0f64; k];
    for i in 0..=n - k {
        win.copy_from_slice(&x[i..i + k]);
        if k % 2 == 1 {
            out.push(median_select(&mut win));
        } else {
            let hi = select_kth(&mut win, k / 2);
            let lo = select_kth(&mut win, k / 2 - 1);
            out.push((lo + hi) / 2.0);
        }
    }
    out
}

fn running_median_copy_ends(x: &[f64], k: usize) -> Vec<f64> {
    let n = x.len();
    let mut out = x.to_vec();
    if k > n {
        return out;
    }
    let h = k / 2;
    let mut win = vec![0.0f64; k];
    let mut i = h;
    while i + h < n {
        win.copy_from_slice(&x[i - h..i - h + k]);
        out[i] = median_select(&mut win);
        i += 1;
    }
    out
}

/// 4253H: running medians of 4 and 2, then 5, then 3, then Hanning; every stage copies its ends.
fn smooth_4253h(x: &[f64]) -> Vec<f64> {
    let n = x.len();
    let mut a = x.to_vec();
    if n >= 5 {
        let m4 = window_medians(x, 4);
        let m = m4.len();
        let mut i = 0;
        while i + 1 < m {
            a[i + 2] = (m4[i] + m4[i + 1]) / 2.0;
            i += 1;
        }
    }
    let b = running_median_copy_ends(&a, 5);
    let a = running_median_copy_ends(&b, 3);
    hanning(&a)
}

// ---- the natives ------------------------------------------------------------------------------------------------------

/// What the Zig bridge answers for no data where a list is wanted: an empty text.
fn empty_text() -> Reply {
    Reply::Value(Answer::Text(Vec::new()))
}

fn no_order(k: usize) -> String {
    format!("argument {k} holds NaN, which has no place in an order")
}

/// A list the Tukey tier sorts: NaN refused, since Zig's sort puts it anywhere.
fn sortable(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<Vec<f64>>, Refusal> {
    let v = lists::numbers(a, vals, k)?;
    if v.as_ref().is_some_and(|v| v.iter().any(|x| x.is_nan())) {
        return Err(a.refuse(no_order(k)));
    }
    Ok(v)
}

/// The data of a hypothesis test: a value that is not finite refused. Zig runs the test on it and answers ok 1 with a
/// p-value of 0 (the NaN statistic's p is clamped to 0) -- the "overwhelming significance" the ok flag exists to stop.
fn test_data(a: &Args, vals: &[RppVal], k: usize) -> Result<Option<Vec<f64>>, Refusal> {
    let v = lists::numbers(a, vals, k)?;
    if v.as_ref().is_some_and(|v| v.iter().any(|x| !x.is_finite())) {
        return Err(a.refuse(format!("argument {k} holds a value that is not finite, which no test can be run on")));
    }
    Ok(v)
}

/// A whole number from 1 counted by the Zig bridge with @intFromFloat; a fraction, NaN and a number past a usize refused.
fn whole_size(a: &Args, v: f64, what: &str) -> Result<usize, Refusal> {
    if v.is_finite() && v.fract() == 0.0 && v >= 0.0 {
        if let Some(n) = index_of(v) {
            return Ok(n);
        }
    }
    Err(a.refuse(format!("{what} {v} is no whole number of this machine's size")))
}

/// Runs a test native: each list through `lists::numbers`; no list (empty or ragged) answers the failed result.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn two_lists(
    name: &'static str,
    args: *const RppVal,
    argc: u32,
    out: *mut RppVal,
    test: fn(&[f64], &[f64]) -> TestResult,
) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native(name, args, argc, out, |a, vals| {
            a.expect(2)?;
            let x = test_data(a, vals, 1)?;
            let y = test_data(a, vals, 2)?;
            Ok(match (x, y) {
                (Some(x), Some(y)) => test(&x, &y).reply(),
                _ => FAILED.reply(),
            })
        })
    }
}

/// tonesample(list, mu) -> [statistic, df, p_value, effect_size, n, ok]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn t_one_sample(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetonesample", args, argc, out, |a, vals| {
            a.expect(2)?;
            let x = test_data(a, vals, 1)?;
            let mu = a.finite(2)?;
            Ok(match x {
                Some(x) => t_test_one_sample_fn(&x, mu).reply(),
                None => FAILED.reply(),
            })
        })
    }
}

/// twelch(list a, list b): Welch's two-sample t
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn t_welch(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { two_lists("stzenginetwelch", args, argc, out, t_test_welch_fn) }
}

/// tstudent(list a, list b): Student's two-sample t, pooled
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn t_student(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { two_lists("stzenginetstudent", args, argc, out, t_test_student_fn) }
}

/// tpaired(list a, list b): the one-sample t of the differences; lengths that differ fail
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn t_paired(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { two_lists("stzenginetpaired", args, argc, out, t_test_paired_fn) }
}

/// chi2gof(list observed, list expected): goodness of fit; lengths that differ fail
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn chi2_gof(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { two_lists("stzenginechi2gof", args, argc, out, chi2_gof_fn) }
}

/// chi2independence(list table row by row, rows, cols): independence; rows * cols must be the list's length
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn chi2_independence(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginechi2independence", args, argc, out, |a, vals| {
            a.expect(3)?;
            let flat = test_data(a, vals, 1)?;
            let rows = a.usize(2)?;
            let cols = a.usize(3)?;
            Ok(match flat {
                Some(f) if rows.checked_mul(cols) == Some(f.len()) => chi2_independence_fn(&f, rows, cols).reply(),
                _ => FAILED.reply(),
            })
        })
    }
}

/// anova(list values, list group sizes): one-way ANOVA; a size below 1 fails, a size that is no whole number is refused
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn anova(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzengineanova", args, argc, out, |a, vals| {
            a.expect(2)?;
            let flat = test_data(a, vals, 1)?;
            let sizes = lists::numbers(a, vals, 2)?;
            let (Some(flat), Some(sizes)) = (flat, sizes) else {
                return Ok(FAILED.reply());
            };
            let mut s = Vec::with_capacity(sizes.len());
            for v in sizes {
                if v < 1.0 {
                    return Ok(FAILED.reply());
                }
                s.push(whole_size(a, v, "the group size")?);
            }
            Ok(anova_fn(&flat, &s).reply())
        })
    }
}

/// correlationtest(list a, list b): is Pearson's r different from 0
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn correlation_test(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { two_lists("stzenginecorrelationtest", args, argc, out, correlation_test_fn) }
}

/// Runs a Tukey native over one sorted list: an empty text for an empty or ragged list.
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
unsafe fn sorted_pair(name: &'static str, args: *const RppVal, argc: u32, out: *mut RppVal, f: fn(&[f64]) -> (f64, f64)) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native(name, args, argc, out, |a, vals| {
            a.expect(1)?;
            let Some(mut v) = sortable(a, vals, 1)? else {
                return Ok(empty_text());
            };
            sort_asc(&mut v);
            let (lo, hi) = f(&v);
            Ok(Reply::numbers([lo, hi]))
        })
    }
}

/// tukeyfourths(list) -> [lower, upper]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_fourths(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { sorted_pair("stzenginetukeyfourths", args, argc, out, fourths) }
}

/// tukeyquartiles(list) -> [lower, upper], the percentile quartiles
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_quartiles(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe { sorted_pair("stzenginetukeyquartiles", args, argc, out, percentile_quartiles) }
}

/// tukeyfences(list, multiplier, convention: from 0.5 the percentile quartiles, else the fourths) -> [lower, upper]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_fences(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeyfences", args, argc, out, |a, vals| {
            a.expect(3)?;
            let v = sortable(a, vals, 1)?;
            let mult = a.f64(2)?;
            let conv = a.f64(3)?;
            let Some(mut v) = v else {
                return Ok(empty_text());
            };
            sort_asc(&mut v);
            let (lo, hi) = if conv >= 0.5 { percentile_quartiles(&v) } else { fourths(&v) };
            let spread = hi - lo;
            Ok(Reply::numbers([lo - mult * spread, hi + mult * spread]))
        })
    }
}

/// tukeylettervalues(list, levels clamped to 1..32) -> [[depth, lower, upper, mid, spread], ...]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_letter_values(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeylettervalues", args, argc, out, |a, vals| {
            a.expect(2)?;
            let v = sortable(a, vals, 1)?;
            let levels_f = a.f64(2)?;
            let Some(mut v) = v else {
                return Ok(empty_text());
            };
            sort_asc(&mut v);
            let levels = index_of(levels_f.min(32.0).max(1.0).trunc()).unwrap_or(1).max(1);
            let rows = letter_values(&v, levels);
            Ok(Reply::List(rows.iter().map(|r| Item::List(r.iter().map(|&x| Item::Num(x)).collect())).collect()))
        })
    }
}

/// tukeymad(list) -> the median absolute deviation, unscaled; 0 for an empty list
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_mad(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeymad", args, argc, out, |a, vals| {
            a.expect(1)?;
            let v = sortable(a, vals, 1)?;
            Ok(Reply::Value(match v {
                Some(v) => Answer::Num(mad(&v)),
                None => Answer::Int(0),
            }))
        })
    }
}

/// tukeybiweight(list, c) -> the biweight midvariance; 0 for an empty list
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_biweight(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeybiweight", args, argc, out, |a, vals| {
            a.expect(2)?;
            let v = sortable(a, vals, 1)?;
            let c = a.f64(2)?;
            Ok(Reply::Value(match v {
                Some(v) => Answer::Num(biweight_midvariance(&v, c)),
                None => Answer::Int(0),
            }))
        })
    }
}

/// tukeytrimean(list) -> (F_lower + 2 M + F_upper) / 4; 0 for an empty list
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_trimean(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeytrimean", args, argc, out, |a, vals| {
            a.expect(1)?;
            let Some(mut v) = sortable(a, vals, 1)? else {
                return Ok(Reply::Value(Answer::Int(0)));
            };
            sort_asc(&mut v);
            Ok(Reply::Value(Answer::Num(trimean(&v))))
        })
    }
}

/// tukeypolish(rows, eps (0.01 when not above 0), max sweeps (at least 1)) ->
/// [common, [row effects], [column effects], [residual rows], sweeps, converged]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_polish(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeypolish", args, argc, out, |a, vals| {
            a.expect(3)?;
            let t = lists::table(a, vals, 1)?;
            let eps_given = a.f64(2)?;
            let max_given = a.f64(3)?;
            let Some((mut z, rows, cols)) = t else {
                return Ok(empty_text());
            };
            let eps = if eps_given > 0.0 { eps_given } else { 0.01 };
            // Zig's @max(1.0, NaN) is 1, as Rust's f64::max is
            let m = max_given.max(1.0);
            if m >= 18_446_744_073_709_551_616.0 {
                return Err(a.refuse(format!("{max_given} sweeps is past the largest count")));
            }
            let max_iter = index_of(m.trunc()).unwrap_or(1);
            let mut row = vec![0.0f64; rows];
            let mut col = vec![0.0f64; cols];
            let r = median_polish(&mut z, rows, cols, &mut row, &mut col, eps, max_iter);
            let nums = |v: &[f64]| Item::List(v.iter().map(|&x| Item::Num(x)).collect());
            let resid = Item::List((0..rows).map(|i| nums(&z[i * cols..(i + 1) * cols])).collect());
            Ok(Reply::List(vec![
                Item::Num(r.common),
                nums(&row),
                nums(&col),
                resid,
                Item::Num(f64_of(r.iterations)),
                Item::Num(if r.converged { 1.0 } else { 0.0 }),
            ]))
        })
    }
}

/// tukeyline(xs, ys, iterations clamped to 0..50) -> [slope, intercept, iterations run]; "" below three points
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_line(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeyline", args, argc, out, |a, vals| {
            a.expect(3)?;
            let xs = lists::numbers(a, vals, 1)?;
            let ys = lists::numbers(a, vals, 2)?;
            let iters_f = a.f64(3)?;
            let (Some(xs), Some(ys)) = (xs, ys) else {
                return Ok(empty_text());
            };
            if ys.len() != xs.len() || xs.len() < 3 {
                return Ok(empty_text());
            }
            // the xs are sorted; the ys are only selected from
            if xs.iter().any(|x| x.is_nan()) {
                return Err(a.refuse(no_order(1)));
            }
            let iters = index_of(iters_f.min(50.0).max(0.0).trunc()).unwrap_or(0);
            let l = resistant_line(&xs, &ys, iters);
            Ok(Reply::numbers([l.slope, l.intercept, f64_of(l.iterations)]))
        })
    }
}

/// tukeyspreadlevel(medians, spreads) -> [slope, intercept, suggested power, ok]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_spread_level(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeyspreadlevel", args, argc, out, |a, vals| {
            a.expect(2)?;
            let med = lists::numbers(a, vals, 1)?;
            let sp = lists::numbers(a, vals, 2)?;
            let (Some(med), Some(sp)) = (med, sp) else {
                return Ok(empty_text());
            };
            if sp.len() != med.len() || med.len() < 2 {
                return Ok(empty_text());
            }
            // the logarithms of the medians are sorted by the resistant line; the spreads' are only selected from
            if med.iter().any(|x| x.is_nan()) {
                return Err(a.refuse(no_order(1)));
            }
            let r = spread_level(&med, &sp);
            Ok(Reply::numbers([r.slope, r.intercept, r.power, if r.ok { 1.0 } else { 0.0 }]))
        })
    }
}

/// tukeyladder(rows, powers) -> [[power, slope, residual scale, ok], ...]
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_ladder(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeyladder", args, argc, out, |a, vals| {
            a.expect(2)?;
            let t = lists::table(a, vals, 1)?;
            let powers = lists::numbers(a, vals, 2)?;
            let (Some((data, rows, cols)), Some(powers)) = (t, powers) else {
                return Ok(empty_text());
            };
            // each rung's residuals are sorted; an infinite value leaves residuals of inf - inf, which have no order either
            if data.iter().any(|x| !x.is_finite()) {
                return Err(a.refuse(String::from(
                    "argument 1 holds a value that is not finite, whose residuals have no place in an order",
                )));
            }
            let rungs = evaluate_ladder(&data, rows, cols, &powers);
            Ok(Reply::List(rungs.iter().map(|r| Item::List(r.iter().map(|&x| Item::Num(x)).collect())).collect()))
        })
    }
}

/// tukeynonadditivity(rows) -> [slope, intercept, suggested power, ok] of the table's median polish
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_non_additivity(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeynonadditivity", args, argc, out, |a, vals| {
            a.expect(1)?;
            let Some((mut z, rows, cols)) = lists::table(a, vals, 1)? else {
                return Ok(empty_text());
            };
            let mut row = vec![0.0f64; rows];
            let mut col = vec![0.0f64; cols];
            let pr = median_polish(&mut z, rows, cols, &mut row, &mut col, 0.01, 10);
            let r = non_additivity_slope(pr.common, &row, &col, &z);
            Ok(Reply::numbers([r.slope, r.intercept, r.power, if r.ok { 1.0 } else { 0.0 }]))
        })
    }
}

/// eda.RECOMMEND_THRESHOLD: the measured threshold past which the ladder recommends a power
pub fn tukey_threshold() -> Result<f64, String> {
    Ok(0.5)
}

/// tukeysmooth(list, kind 0..5, end rule 1 copy | 2 tukey, do ends, twice) -> the smoothed list; "" below four values or
/// for a kind or end rule outside those
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_smooth(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeysmooth", args, argc, out, |a, vals| {
            a.expect(5)?;
            let x = lists::numbers(a, vals, 1)?;
            let kind = a.i64(2)?;
            let er = a.i64(3)?;
            let do_ends = a.f64(4)? != 0.0;
            let twice = a.f64(5)? != 0.0;
            let Some(x) = x else {
                return Ok(empty_text());
            };
            if x.len() < 4 || !(0..=5).contains(&kind) || !(1..=2).contains(&er) {
                return Ok(empty_text());
            }
            let end_rule = if er == 1 { EndRule::Copy } else { EndRule::Tukey };
            let mut out_v = vec![0.0f64; x.len()];
            if twice {
                smooth_twice(&x, kind, end_rule, do_ends, &mut out_v);
            } else {
                smooth(&x, kind, end_rule, do_ends, &mut out_v);
            }
            Ok(Reply::numbers(out_v))
        })
    }
}

/// tukeyhanning(list) -> (1, 2, 1) / 4 on the interior, the ends copied
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_hanning(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeyhanning", args, argc, out, |a, vals| {
            a.expect(1)?;
            Ok(match lists::numbers(a, vals, 1)? {
                Some(x) => Reply::numbers(hanning(&x)),
                None => empty_text(),
            })
        })
    }
}

/// tukeywindowmedians(list, k) -> the n - k + 1 medians of every window of k; "" for k outside 1..n
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_window_medians(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeywindowmedians", args, argc, out, |a, vals| {
            a.expect(2)?;
            let x = lists::numbers(a, vals, 1)?;
            let k = a.i64(2)?;
            let Some(x) = x else {
                return Ok(empty_text());
            };
            let Some(k) = usize::try_from(k).ok().filter(|&k| k >= 1 && k <= x.len()) else {
                return Ok(empty_text());
            };
            Ok(Reply::numbers(window_medians(&x, k)))
        })
    }
}

/// tukeysmooth4253h(list, twice) -> 4253H, ends copied; twice adds the 4253H of the rough back; "" below seven values
///
/// # Safety
/// `args`, `argc` and `out` are as Haro passes them to every native.
pub unsafe extern "C" fn tukey_smooth_4253h(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
    // SAFETY: as this function's contract says.
    unsafe {
        lists::native("stzenginetukeysmooth4253h", args, argc, out, |a, vals| {
            a.expect(2)?;
            let x = lists::numbers(a, vals, 1)?;
            let twice = a.f64(2)? != 0.0;
            let Some(x) = x else {
                return Ok(empty_text());
            };
            if x.len() < 7 {
                return Ok(empty_text());
            }
            let mut out_v = smooth_4253h(&x);
            if twice {
                let rough: Vec<f64> = x.iter().zip(&out_v).map(|(a, b)| a - b).collect();
                let sr = smooth_4253h(&rough);
                for (o, s) in out_v.iter_mut().zip(sr) {
                    *o += s;
                }
            }
            Ok(Reply::numbers(out_v))
        })
    }
}

#[cfg(test)]
mod gamma_vectors;

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn the_test_blocks_of_special_zig() {
        assert!(close(erf_fn(1.0), 0.8427007929497149, 1e-14));
        assert!(close(erfc_fn(6.0), 2.1519736712498913e-17, 1e-26));
        assert!(close(normal_quantile_fn(0.975), 1.959963984540054, 1e-9));
        assert!(close(t_quantile_fn(0.975, 4.0), 2.7764451051977987, 1e-8));
        assert!(close(chi2_quantile_fn(0.95, 1.0), 3.841458820694124, 1e-8));
        assert!(close(f_quantile_fn(0.95, 3.0, 10.0), 3.708264819046839, 1e-8));
        assert!(close(beta_i_fn(1.0, 1.0, 0.37), 0.37, 1e-14));
        assert_eq!(zig_gamma(5.0), 24.0);
        assert!(close(zig_gamma(0.654), 1.377260301981044573, 1e-14));
        assert!(close(zig_gamma(-2.80), -1.13860211111081424930673, 1e-13));
        assert!(close(zig_lgamma(0.5), 0.5723649429247001, 1e-14));
        assert_eq!(zmath::pow(2.0, 10.0), 1024.0);
        assert_eq!(zmath::pow(2.0, -2.0), 0.25);
        assert!(close(zmath::pow(10.0, 0.3), 1.9952623149688795, 1e-14));
    }

    #[test]
    fn the_tukey_tier_answers_as_eda_zig_does() {
        assert_eq!(fourths(&[1.0, 2.0, 3.0, 4.0]), (1.5, 3.5));
        assert_eq!(percentile_quartiles(&[1.0, 2.0, 3.0, 4.0]), (1.75, 3.25));
        let (mut z, mut row, mut col) = (vec![1.0, 2.0, 3.0, 4.0], vec![0.0; 2], vec![0.0; 2]);
        let r = median_polish(&mut z, 2, 2, &mut row, &mut col, 0.01, 10);
        assert_eq!((r.common, r.iterations, r.converged), (2.5, 1, true));
        assert_eq!((row, col), (vec![-1.0, 1.0], vec![-0.5, 0.5]));
        let l = resistant_line(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[2.0, 4.0, 6.0, 8.0, 10.0, 12.0], 0);
        assert_eq!((l.slope, l.intercept, l.iterations), (2.0, 0.0, 0));
        assert_eq!(window_medians(&[1.0, 3.0, 2.0, 5.0], 2), vec![2.0, 2.5, 3.5]);
        assert_eq!(smooth_4253h(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]), vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        let mut o = vec![0.0; 5];
        smooth(&[1.0, 5.0, 2.0, 8.0, 3.0], 0, EndRule::Copy, false, &mut o);
        assert_eq!(o, vec![1.0, 2.0, 5.0, 3.0, 3.0]);
        assert_eq!(mad(&[1.0, 2.0, 3.0, 4.0, 100.0]), 1.0);
        assert_eq!(trimean(&[1.0, 2.0, 3.0, 4.0, 5.0]), 3.0);
    }

    /// std.math.gamma and lgamma to the last bit (they go through stz_zmath's exp, log, sin, cos and pow).
    #[test]
    fn gamma_parity_with_the_zig() {
        for (name, f, v) in [
            ("gamma", zig_gamma as fn(f64) -> f64, super::gamma_vectors::GAMMA),
            ("lgamma", zig_lgamma as fn(f64) -> f64, super::gamma_vectors::LGAMMA),
        ] {
            for &(xin, want) in v {
                let x = f64::from_bits(xin);
                let got = f(x).to_bits();
                assert_eq!(got, want, "{name}({x:e} = {xin:#018x}): {got:#018x}, the Zig answers {want:#018x}");
            }
        }
    }
}
