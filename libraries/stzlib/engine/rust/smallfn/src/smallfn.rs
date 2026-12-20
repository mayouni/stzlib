//! Small numeric helpers: minimum and maximum, absolute value and sign, clamp, interpolation, the tests for NaN and
//! infinity, rounding, the floored remainder, power, square root and logarithms.
//!
//! The twin of `engine/src/smallfn.zig` (stzlib 9f08c4dec), function for function and in the same order. Every
//! function takes and answers doubles as the Zig ones do. Zig's builtins map to the methods of `f64` that compile to the
//! same operation: `@min` and `@max` to `min` and `max` (both answer the operand that is not NaN, as Zig's language
//! reference says of its builtins), `@abs`, `@ceil`, `@floor`, `@trunc` and `@sqrt` to their namesakes, `@round` to
//! `round` (halves away from zero, in both), `@log` to `ln`, `@log10` to `log10`, `@exp` to `exp`.
//!
//! Two pieces of Zig's standard library are ported here, since `f64` has no twin of them: `std.math.pow` (Zig 0.15.2,
//! `lib/std/math/pow.zig`, itself a port of Go's), which is not the C library's `pow` -- it multiplies by repeated
//! squaring and answers its own special cases -- with the `frexp`, `modf` and `ldexp` it calls; and the floored
//! remainder of `@mod`.
use stz_zmath::ZigMath;

// ---- minimum, maximum, absolute value, sign ------------------------------------------------------------------------------

pub fn min(a: f64, b: f64) -> f64 {
    a.min(b)
}

pub fn max(a: f64, b: f64) -> f64 {
    a.max(b)
}

pub fn abs(x: f64) -> f64 {
    x.abs()
}

pub fn sign(x: f64) -> i32 {
    if x > 0.0 {
        return 1;
    }
    if x < 0.0 {
        return -1;
    }
    0
}

// ---- clamp, interpolation ----------------------------------------------------------------------------------------------

pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    lo.max(x.min(hi))
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub fn map_range(x: f64, in_lo: f64, in_hi: f64, out_lo: f64, out_hi: f64) -> f64 {
    if in_hi == in_lo {
        return out_lo;
    }
    out_lo + (x - in_lo) * (out_hi - out_lo) / (in_hi - in_lo)
}

// ---- NaN, infinity, finite ---------------------------------------------------------------------------------------------

pub fn is_nan(x: f64) -> i32 {
    if x.is_nan() { 1 } else { 0 }
}

pub fn is_inf(x: f64) -> i32 {
    if x.is_infinite() { 1 } else { 0 }
}

pub fn is_finite(x: f64) -> i32 {
    if x.is_finite() { 1 } else { 0 }
}

// ---- rounding ----------------------------------------------------------------------------------------------------------

pub fn ceil(x: f64) -> f64 {
    x.ceil()
}

pub fn floor(x: f64) -> f64 {
    x.floor()
}

pub fn round(x: f64) -> f64 {
    x.round()
}

pub fn trunc(x: f64) -> f64 {
    x.trunc()
}

// ---- remainder, power, square root, logarithms ---------------------------------------------------------------------------

/// The Zig file's `fmod`: 0 for a divisor of 0, else `@mod`.
pub fn fmod(x: f64, y: f64) -> f64 {
    if y == 0.0 {
        return 0.0;
    }
    float_mod(x, y)
}

pub fn pow(base: f64, exp: f64) -> f64 {
    zig_pow(base, exp)
}

pub fn sqrt(x: f64) -> f64 {
    if x < 0.0 {
        return 0.0;
    }
    x.sqrt()
}

pub fn log_e(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    x.zln()
}

pub fn log10(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    x.zlog10()
}

// ---- Zig's @mod on doubles ------------------------------------------------------------------------------------------------

/// `@mod(x, y)` for doubles: the remainder of the floored division, with the divisor's sign, which Zig's language
/// reference (0.15.2) defines by `(@divFloor(a, b) * b) + @mod(a, b) == a` for every divisor but 0. The remainder of
/// the truncated division (`%`, C's fmod) is moved by one divisor when its sign differs from the divisor's, and reduced
/// once more, so it stays below the divisor in size.
pub fn float_mod(x: f64, y: f64) -> f64 {
    let a = x % y;
    if a != 0.0 && ((a < 0.0) != (y < 0.0)) { (a + y) % y } else { a }
}

// ---- std.math.pow of Zig 0.15.2, for f64 -----------------------------------------------------------------------------------

/// `std.math.pow(f64, x, y)`, its special cases first, in its order.
pub fn zig_pow(x: f64, y: f64) -> f64 {
    // pow(x, +-0) = 1 for all x; pow(1, y) = 1 for all y
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    // pow(nan, y) = nan; pow(x, nan) = nan
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    // pow(x, 1) = x
    if y == 1.0 {
        return x;
    }
    if x == 0.0 {
        if y < 0.0 {
            // pow(+-0, y) = +-inf for y an odd integer; +inf for any other y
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
        // pow(-1, +-inf) = 1
        if x == -1.0 {
            return 1.0;
        }
        // pow(x, +inf) = +0 for |x| < 1; pow(x, -inf) = +0 for |x| > 1
        if (x.abs() < 1.0) == (y == f64::INFINITY) {
            return 0.0;
        }
        // pow(x, -inf) = +inf for |x| < 1; pow(x, +inf) = +inf for |x| > 1
        return f64::INFINITY;
    }
    if x.is_infinite() {
        if x == f64::NEG_INFINITY {
            return zig_pow(1.0 / x, -y);
        }
        // pow(+inf, y) = +0 for y < 0, +inf for y > 0 (y is neither 0 nor NaN here)
        if y < 0.0 {
            return 0.0;
        }
        if y > 0.0 {
            return f64::INFINITY;
        }
    }
    // the square root, as a special case
    if y == 0.5 {
        return x.sqrt();
    }
    if y == -0.5 {
        return 1.0 / x.sqrt();
    }

    let (mut yi, mut yf) = modf(y.abs());
    if yf != 0.0 && x < 0.0 {
        return f64::NAN;
    }
    // 1 << 63, as the Zig file compares it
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

    // a *= x^yi
    let (mut x1, mut xe) = frexp(x);
    // Zig's @intFromFloat, checked: yi is whole and below 2^63 here
    let mut i: i64 = stz_seam::exact_i64(yi).expect("the integer part of the exponent is below 2^63");
    // math.floatExponentBits(f64) + 1 = 12
    const OVERFLOW: i32 = 1 << 12;
    while i != 0 {
        if xe < -OVERFLOW || OVERFLOW < xe {
            // catch xe before it overflows the left shift below; the final ldexp under- or overflows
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

/// The Zig file's `isOddInteger`.
fn is_odd_integer(x: f64) -> bool {
    // 2^53: every double from it is an even integer
    if x.abs() >= 9_007_199_254_740_992.0 {
        return false;
    }
    let (ipart, fpart) = modf(x);
    // Zig's @intFromFloat into i64, exact: ipart is whole and below 2^53 in size
    fpart == 0.0 && stz_seam::exact_i64(ipart).is_some_and(|n| n & 1 == 1)
}

/// `std.math.modf` for f64: (the integer part, the fractional part), each with x's sign.
fn modf(x: f64) -> (f64, f64) {
    let ipart = x.trunc();
    (ipart, x - ipart)
}

const MANT_BITS: u32 = 52;
const MANT_MASK: u64 = (1u64 << MANT_BITS) - 1;
const SIGN_MASK: u64 = 1u64 << 63;

/// `std.math.frexp` for f64: (the significand, from 0.5 to 1 in size, and the exponent), with x = significand * 2^exp.
fn frexp(x: f64) -> (f64, i32) {
    const UNREAL_EXPONENT: u64 = (1 << 11) - 1;
    const BIAS: i32 = (1 << 10) - 2;
    const EXP_MASK: u64 = UNREAL_EXPONENT << MANT_BITS;
    const ZERO_EXPONENT: u64 = 1022u64 << MANT_BITS;
    const EXP_MIN: i32 = -1022;
    // floatMantissaBits(f64) - floatFractionalBits(f64): 52 - 52
    const ONES_PLACE: i32 = 0;
    const EXTRA_DENORM_SHIFT: u32 = 1;

    let mut v = x.to_bits();
    let m = v & MANT_MASK;
    let e = (v >> MANT_BITS) & UNREAL_EXPONENT;
    let exponent: i32;
    if e == 0 {
        if m != 0 {
            // subnormal: @clz of the 52-bit mantissa
            let offset = m.leading_zeros() - (64 - MANT_BITS);
            let shift = offset + EXTRA_DENORM_SHIFT;
            v &= SIGN_MASK;
            v |= ZERO_EXPONENT;
            // math.shl on the 52-bit mantissa: the bits shifted past it are dropped (shift is at most 52)
            v |= (m << shift) & MANT_MASK;
            exponent = EXP_MIN - i32::try_from(offset).expect("an offset is below 52") + ONES_PLACE;
        } else {
            // +-0 = (+-0, 0)
            exponent = 0;
        }
    } else if e == UNREAL_EXPONENT {
        // +-inf = (+-inf, 0); NaN's exponent is undefined in Zig, 0 here
        exponent = 0;
    } else {
        v &= !EXP_MASK;
        v |= ZERO_EXPONENT;
        exponent = i32::try_from(e).expect("an exponent field is below 2^11") - BIAS;
    }
    (f64::from_bits(v), exponent)
}

/// `std.math.ldexp` for f64 (`scalbn` is its alias): x * 2^n, rounded to the nearest, ties to even.
fn ldexp(x: f64, n: i32) -> f64 {
    // 2 * floatExponentMax(f64)
    const MAX_BIASED_EXPONENT: i32 = 2 * 1023;
    const MANT: i32 = 52;

    let repr = x.to_bits();
    let sign_bit = repr & SIGN_MASK;

    if x.is_nan() || !x.is_finite() {
        return x;
    }

    let mut exponent: i32 = i32::try_from((repr << 1) >> (MANT_BITS + 1)).expect("an exponent field is below 2^11");
    if exponent == 0 {
        exponent += 11 - i32::try_from((repr << 1).leading_zeros()).expect("a count is below 65");
    }

    if n >= 0 {
        if n > MAX_BIASED_EXPONENT - exponent {
            // overflow: +/- inf
            return f64::from_bits(f64::INFINITY.to_bits() | sign_bit);
        } else if exponent + n <= 0 {
            // the result is subnormal
            return f64::from_bits((repr << shift_amount(n)) | sign_bit);
        } else if exponent <= 0 {
            // the result is normal, but needs shifting
            let mut result = u64::try_from(n + exponent).expect("a biased exponent is positive here") << MANT_BITS;
            result |= (repr << shift_amount(1 - exponent)) & MANT_MASK;
            return f64::from_bits(result | sign_bit);
        }
        // the result needs no shifting
        return f64::from_bits(repr + (u64::try_from(n).expect("n is positive here") << MANT_BITS));
    }

    if n <= -exponent {
        if n < -(MANT + exponent) {
            // severe underflow: +/- 0
            return f64::from_bits(sign_bit);
        }
        // the result underflowed: shift and round
        let shift = shift_amount((-n).min(-(exponent + n) + 1));
        let exact_tie = repr.trailing_zeros() == shift - 1;
        let mut result = repr & MANT_MASK;
        // the integer bit
        result |= u64::from(exponent > 0) << MANT_BITS;
        result >>= shift - 1;
        // round, ties to even
        result = ((result + 1) >> 1) & !u64::from(exact_tie);
        return f64::from_bits(result | sign_bit);
    }

    // the result is exact, and needs no shifting
    f64::from_bits(repr - (u64::try_from(-n).expect("-n is positive here") << MANT_BITS))
}

/// Zig's `@intCast` of a shift amount to `Log2Int(u64)`, checked: from 0 to 63.
fn shift_amount(n: i32) -> u32 {
    let s = u32::try_from(n).expect("a shift amount is not negative");
    assert!(s < 64, "a shift amount is below 64");
    s
}

// ---- the test blocks of smallfn.zig, and the pieces of std.math --------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn near(want: f64, got: f64) -> bool {
        (want - got).abs() <= 0.001
    }

    #[test]
    fn t_min_max_abs_sign() {
        assert!(near(2.0, min(2.0, 5.0)));
        assert!(near(5.0, max(2.0, 5.0)));
        assert!(near(3.0, abs(-3.0)));
        assert_eq!(-1, sign(-5.0));
        assert_eq!(1, sign(5.0));
        assert_eq!(0, sign(0.0));
    }

    #[test]
    fn t_clamp_lerp_map_range() {
        assert!(near(5.0, clamp(10.0, 0.0, 5.0)));
        assert!(near(0.0, clamp(-1.0, 0.0, 5.0)));
        assert!(near(5.0, lerp(0.0, 10.0, 0.5)));
        assert!(near(50.0, map_range(5.0, 0.0, 10.0, 0.0, 100.0)));
    }

    #[test]
    fn t_nan_inf_finite() {
        assert_eq!(1, is_nan(f64::NAN));
        assert_eq!(1, is_inf(f64::INFINITY));
        assert_eq!(1, is_finite(42.0));
    }

    #[test]
    fn t_rounding() {
        assert!(near(4.0, ceil(3.2)));
        assert!(near(3.0, floor(3.9)));
        assert!(near(4.0, round(3.5)));
        assert!(near(3.0, trunc(3.9)));
    }

    #[test]
    fn t_math_ops() {
        assert!(near(8.0, pow(2.0, 3.0)));
        assert!(near(3.0, sqrt(9.0)));
        assert!(near(1.0, fmod(7.0, 3.0)));
    }

    #[test]
    fn t_mod_has_the_divisors_sign() {
        assert_eq!(2.0, float_mod(-7.0, 3.0));
        assert_eq!(-2.0, float_mod(7.0, -3.0));
        assert_eq!(-1.0, float_mod(-7.0, -3.0));
        assert_eq!(1.5, float_mod(7.5, 2.0));
    }

    #[test]
    fn t_pow_exact_cases() {
        assert_eq!(1024.0, zig_pow(2.0, 10.0));
        assert_eq!(1000.0, zig_pow(10.0, 3.0));
        assert_eq!(0.5, zig_pow(2.0, -1.0));
        assert_eq!(0.01, zig_pow(10.0, -2.0));
        assert_eq!(-8.0, zig_pow(-2.0, 3.0));
        assert_eq!(2.25, zig_pow(1.5, 2.0));
        assert!(zig_pow(-8.0, 1.5).is_nan());
        assert_eq!(f64::INFINITY, zig_pow(0.0, -1.0));
        assert_eq!(f64::NEG_INFINITY, zig_pow(-0.0, -1.0));
    }

    #[test]
    fn t_frexp_and_ldexp() {
        assert_eq!((0.625, 4), frexp(10.0));
        assert_eq!((-0.5, 2), frexp(-2.0));
        assert_eq!((0.5, -1073), frexp(f64::from_bits(1)));
        assert_eq!(24.0, ldexp(1.5, 4));
        assert_eq!(f64::from_bits(1), ldexp(0.5, -1073));
        assert_eq!(f64::INFINITY, ldexp(1.0, 5000));
        assert_eq!(0.0, ldexp(1.0, -5000));
    }
}
