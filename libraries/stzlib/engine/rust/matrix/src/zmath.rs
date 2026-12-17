//! The three functions of Zig's standard library the matrix group calls, ported from Zig 0.15.2
//! (lib/std/math/pow.zig, hypot.zig, frexp.zig, ldexp.zig), so the arithmetic is the Zig engine's and not this
//! platform's libm's: `std.math.pow` (Go's algorithm: repeated squaring of the significand for the integer part of
//! the exponent) and `std.math.hypot` (the fused form, `@mulAdd`, which Zig takes for f64).
//!
//! Where the Zig calls `@exp` and `@log` (the fractional part of a power), this calls stz_zmath's, compiler_rt's in
//! Rust, so the arithmetic is the same to the last bit (until 2026-12-17 it called the platform's f64::exp and ln).
use stz_zmath::ZigMath;

/// 2^54, exact: scales a subnormal into the normal range without rounding.
const TWO54: f64 = 18_014_398_509_481_984.0;

/// x = m * 2^e with 0.5 <= |m| < 1 (frexp.zig); (x, 0) for 0, an infinity and NaN.
pub fn frexp(x: f64) -> (f64, i32) {
    let bits = x.to_bits();
    let e = (bits >> 52) & 0x7ff;
    if e == 0 {
        if x == 0.0 {
            return (x, 0);
        }
        // a subnormal: scaled by 2^54 it is normal, and the scaling is exact
        let (m, k) = frexp(x * TWO54);
        return (m, k - 54);
    }
    if e == 0x7ff {
        return (x, 0);
    }
    let m = f64::from_bits((bits & !(0x7ffu64 << 52)) | (1022u64 << 52));
    (m, i32::try_from(e).unwrap_or(0) - 1022)
}

/// 2^t for -1074 <= t <= 1023, exactly.
fn pow2(t: i64) -> f64 {
    if t >= -1022 {
        f64::from_bits(u64::try_from(t + 1023).unwrap_or(0) << 52)
    } else {
        f64::from_bits(1u64 << u32::try_from(t + 1074).unwrap_or(0))
    }
}

/// x * 2^n, rounded once to the nearest double (ldexp.zig, which Zig's scalbn is).
pub fn ldexp(x: f64, n: i32) -> f64 {
    if !x.is_finite() || x == 0.0 {
        return x;
    }
    let (m, e) = frexp(x);
    let t = i64::from(e) + i64::from(n);
    if t > 1024 {
        return f64::INFINITY.copysign(x);
    }
    if t == 1024 {
        // m * 2^1024 = (2m) * 2^1023, and doubling m is exact
        return (m * 2.0) * pow2(1023);
    }
    if t < -1074 {
        // |m| * 2^t < 2^-1075: below half the least subnormal, so it rounds to zero
        return 0.0f64.copysign(x);
    }
    // one multiplication by an exact power of two: one rounding, and none at all for a normal result
    m * pow2(t)
}

/// std.math.isOddInteger, as pow.zig writes it.
fn is_odd_integer(x: f64) -> bool {
    if x.abs() >= 9_007_199_254_740_992.0 {
        return false;
    }
    let ip = x.trunc();
    if x - ip != 0.0 {
        return false;
    }
    match stz_seam::exact_i64(ip) {
        Some(i) => i & 1 == 1,
        None => false,
    }
}

/// std.math.pow(f64, x, y), Zig 0.15.2.
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if y == 1.0 {
        return x;
    }
    if x == 0.0 {
        if y < 0.0 {
            if is_odd_integer(y) {
                return f64::INFINITY.copysign(x);
            }
            return f64::INFINITY;
        }
        if is_odd_integer(y) {
            return x;
        }
        return 0.0;
    }
    if y.is_infinite() {
        if x == -1.0 {
            return 1.0;
        }
        if (x.abs() < 1.0) == (y == f64::INFINITY) {
            return 0.0;
        }
        return f64::INFINITY;
    }
    if x.is_infinite() {
        if x == f64::NEG_INFINITY {
            return pow(1.0 / x, -y);
        }
        if y < 0.0 {
            return 0.0;
        }
        return f64::INFINITY;
    }
    if y == 0.5 {
        return x.sqrt();
    }
    if y == -0.5 {
        return 1.0 / x.sqrt();
    }

    // modf(|y|)
    let ay = y.abs();
    let mut yi = ay.trunc();
    let mut yf = ay - yi;

    if yf != 0.0 && x < 0.0 {
        return f64::NAN;
    }
    if yi >= 9_223_372_036_854_775_808.0 {
        return (y * x.zln()).zexp();
    }

    // a = a1 * 2^ae
    let mut a1: f64 = 1.0;
    let mut ae: i32 = 0;

    // a *= x^yf
    if yf != 0.0 {
        if yf > 0.5 {
            yf -= 1.0;
            yi += 1.0;
        }
        a1 = (yf * x.zln()).zexp();
    }

    // a *= x^yi, by repeated squaring of the significand
    let (mut x1, mut xe) = frexp(x);
    // yi is whole and below 2^63, checked above
    let mut i = stz_seam::exact_i64(yi).expect("pow: the integer part of the exponent is whole and below 2^63");
    const OVERFLOW_SHIFT: i32 = 1 << 12; // 1 << (floatExponentBits(f64) + 1)
    while i != 0 {
        if xe < -OVERFLOW_SHIFT || OVERFLOW_SHIFT < xe {
            ae += xe;
            break;
        }
        if i & 1 == 1 {
            a1 *= x1;
            ae += xe;
        }
        x1 *= x1;
        xe <<= 1;
        if x1 < 0.5 {
            x1 += x1;
            xe -= 1;
        }
        i >>= 1;
    }

    // a *= a1 * 2^ae
    if y < 0.0 {
        a1 = 1.0 / a1;
        ae = -ae;
    }
    ldexp(a1, ae)
}

/// The spacing between x and its neighbour one bit away (std.math.floatEpsAt).
fn eps_at(x: f64) -> f64 {
    (x - f64::from_bits(x.to_bits() ^ 1)).abs()
}

/// hypotFused of hypot.zig: the f64 form, with fused multiply-adds.
fn hypot_fused(x: f64, y: f64) -> f64 {
    let r = x.mul_add(x, y * y).sqrt();
    let rr = r * r;
    let xx = x * x;
    let z = (-y).mul_add(y, rr - xx) + r.mul_add(r, -rr) - x.mul_add(x, -xx);
    r - z / (2.0 * r)
}

/// std.math.hypot(f64), Zig 0.15.2: sqrt(x^2 + y^2) without needless overflow or underflow.
pub fn hypot(x: f64, y: f64) -> f64 {
    let lower = f64::MIN_POSITIVE.sqrt();
    let upper = (f64::MAX / 2.0).sqrt();
    let incre = (f64::EPSILON / 2.0).sqrt();
    let scale = eps_at(incre);
    if x.is_infinite() || y.is_infinite() {
        return f64::INFINITY;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    let mut major = x.abs();
    let mut minor = y.abs();
    if minor > major {
        std::mem::swap(&mut major, &mut minor);
    }
    if major * incre >= minor {
        return major;
    }
    if major > upper {
        return hypot_fused(major * scale, minor * scale) / scale;
    }
    if minor < lower {
        return hypot_fused(major / scale, minor / scale) * scale;
    }
    hypot_fused(major, minor)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pow_takes_the_zig_special_cases() {
        assert_eq!(pow(3.0, 2.0), 9.0);
        assert_eq!(pow(9.0, 0.5), 3.0);
        assert_eq!(pow(2.0, -2.0), 0.25);
        assert_eq!(pow(0.0, -1.0), f64::INFINITY);
        assert!(pow(-8.0, 1.0 / 3.0).is_nan());
        assert_eq!(pow(0.0, 0.0), 1.0);
        assert_eq!(pow(2.0, -1100.0), 0.0);
    }

    #[test]
    fn hypot_is_exact_on_a_pythagorean_triple() {
        assert_eq!(hypot(3.0, 4.0), 5.0);
        assert_eq!(hypot(0.0, 3.0), 3.0);
        assert_eq!(hypot(0.3, 0.4), 0.5);
    }

    #[test]
    fn ldexp_rounds_once() {
        assert_eq!(ldexp(1.5, 4), 24.0);
        assert_eq!(ldexp(1.0, -1074), f64::from_bits(1));
        assert_eq!(ldexp(1.0, -1076), 0.0);
        assert_eq!(ldexp(1.0, 1024), f64::INFINITY);
    }
}
