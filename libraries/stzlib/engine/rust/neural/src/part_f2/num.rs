//! The number conversions and the f32 functions of the OCR pipeline (NEURAL-SPLIT-01 part F2), written so that no
//! `as` narrows (the desk's rule) and each computes as Zig 0.15.2 does:
//!
//! * `f32_of` is Zig's `@floatCast` from f64 to f32: IEEE round to nearest, ties to even, a value past f32 becoming an
//!   infinity (the algorithm of stz_gpucore's num.rs, which this crate does not depend on, kept the same);
//! * `cut_usize`, `cut_i64`, `cut_u8` are Zig's `@intFromFloat`: the value cut toward zero. A value the type cannot hold
//!   (NaN, an infinity, past the type) STOPS the host in the Zig; here it is `Fail::Stop`, which the native refuses
//!   with;
//! * `fu` and `fu32` are Zig's `@floatFromInt` of a size to f64 and f32: exact below 2^53 (f64) and 2^24 (f32), the
//!   nearest value above, as the conversion rounds;
//! * `tanf`, `sinf`, `cosf` and `expf` are Zig's compiler_rt (lib/compiler_rt/tan.zig, sin.zig, cos.zig, trig.zig,
//!   exp.zig; ports of musl). The Zig stz_neural.dll imports none of them from the C runtime (its import table names
//!   erff, expm1f, log1pf, lroundf, powf, tanhf, pow, acos and frexp of the C runtime's math), so `@tan`, `@sin`, `@cos`
//!   and `@exp` on an f32 are these; Rust's are the C runtime's, which may differ in the last bit. The three
//!   trigonometric functions take the pipeline's angles, every one within 3.12 degrees (0.055 radians), and are ported
//!   for |x| <= 9*pi/4, the arguments compiler_rt reduces without its large-argument reduction; above that they answer
//!   Rust's own value (no caller reaches it).
//!
//! `@sqrt`, `@floor`, `@ceil`, `@trunc`, `@round` (halves away from zero) and `@abs` are exact everywhere and are Rust's
//! own; Zig's `@min` and `@max` on floats answer the other operand of a NaN, as Rust's `min` and `max` do, so
//! `std.math.clamp(v, lo, hi)` (`@max(lo, @min(v, hi))`) is `zclamp` here, never Rust's `clamp` (which answers NaN).

use super::Fail;

/// f64 to f32, rounded to nearest with ties to even: Zig's @floatCast.
pub fn f32_of(x: f64) -> f32 {
    let b = x.to_bits();
    let sign: u32 = if b >> 63 == 1 { 0x8000_0000 } else { 0 };
    let exp = (b >> 52) & 0x7ff;
    let man = b & 0x000f_ffff_ffff_ffff;
    if exp == 0x7ff {
        if man == 0 {
            return f32::from_bits(sign | 0x7f80_0000);
        }
        let top = u32::try_from(man >> 29).unwrap_or(0);
        return f32::from_bits(sign | 0x7fc0_0000 | top);
    }
    if exp == 0 {
        // zero, or an f64 subnormal: far below half of f32's smallest subnormal
        return f32::from_bits(sign);
    }
    let e = i64::try_from(exp).unwrap_or(0) - 1023; // value = full * 2^(e - 52)
    let full: u64 = man | (1u64 << 52);
    let fe = e + 127;
    if fe >= 0xff {
        return f32::from_bits(sign | 0x7f80_0000);
    }
    // the number of low bits of `full` that do not fit: 29 for a normal f32, more for a subnormal one
    let shift: u32 = if fe >= 1 { 29 } else { u32::try_from(29 + 1 - fe).unwrap_or(u32::MAX) };
    if shift > 60 {
        return f32::from_bits(sign);
    }
    let mut m = full >> shift;
    let rem = full & ((1u64 << shift) - 1);
    let half = 1u64 << (shift - 1);
    if rem > half || (rem == half && (m & 1) == 1) {
        m += 1;
    }
    if fe >= 1 {
        let mut fe = u64::try_from(fe).unwrap_or(0);
        if m == (1u64 << 24) {
            m >>= 1;
            fe += 1;
            if fe >= 0xff {
                return f32::from_bits(sign | 0x7f80_0000);
            }
        }
        let bits = u32::try_from((fe << 23) | (m & 0x7f_ffff)).unwrap_or(0);
        f32::from_bits(sign | bits)
    } else {
        // a subnormal f32; a carry into bit 23 makes the smallest normal, which these bits already say
        f32::from_bits(sign | u32::try_from(m).unwrap_or(0))
    }
}

fn no_value(what: &str, x: f64, of: &str) -> Fail {
    Fail::Stop(format!("{what} is {x}, which has no value of {of} (the Zig's @intFromFloat stops the host there)"))
}

/// `x` cut toward zero as an i64.
pub fn cut_i64(x: f64, what: &str) -> Result<i64, Fail> {
    stz_seam::exact_i64(x.trunc()).ok_or_else(|| no_value(what, x, "a 64-bit integer"))
}

/// `x` cut toward zero as a size.
pub fn cut_usize(x: f64, what: &str) -> Result<usize, Fail> {
    stz_seam::exact_u64(x.trunc())
        .and_then(|v| usize::try_from(v).ok())
        .ok_or_else(|| no_value(what, x, "a size of this machine"))
}

/// `x` cut toward zero as an i32.
pub fn cut_i32(x: f64, what: &str) -> Result<i32, Fail> {
    let v = cut_i64(x, what)?;
    i32::try_from(v).map_err(|_| no_value(what, x, "a 32-bit integer"))
}

/// `x` cut toward zero as a u8.
pub fn cut_u8(x: f64, what: &str) -> Result<u8, Fail> {
    let v = cut_i64(x, what)?;
    u8::try_from(v).map_err(|_| no_value(what, x, "a byte"))
}

/// An f32 cut toward zero as a size (`@intFromFloat` of an f32).
pub fn cut_usize32(x: f32, what: &str) -> Result<usize, Fail> {
    cut_usize(f64::from(x), what)
}

/// A u64 as the nearest double (exact below 2^53).
pub fn f64_of_u64(n: u64) -> f64 {
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xffff_ffff).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// A size as f64: Zig's @floatFromInt (exact below 2^53).
pub fn fu(n: usize) -> f64 {
    f64_of_u64(u64::try_from(n).unwrap_or(u64::MAX))
}

/// A size as f32: Zig's @floatFromInt, rounded to nearest once (the u64 to f32 conversion LLVM makes). Exact below 2^24,
/// every pixel coordinate; above, the nearest f32 of the integer, which an exact f64 below 2^53 rounds to the same.
pub fn fu32(n: usize) -> f32 {
    f32_of(fu(n))
}

/// An i32 as f32 (Zig's @floatFromInt): exact below 2^24 in magnitude.
pub fn fi32(n: i32) -> f32 {
    f32_of(f64::from(n))
}

/// std.math.clamp: `@max(lo, @min(v, hi))`, a NaN taking the bound's value.
pub fn zclamp(v: f64, lo: f64, hi: f64) -> f64 {
    lo.max(v.min(hi))
}

/// std.math.clamp of f32.
pub fn zclamp32(v: f32, lo: f32, hi: f32) -> f32 {
    lo.max(v.min(hi))
}

// ---- compiler_rt -----------------------------------------------------------------------------------------------------------

/// std.math.ldexp (scalbn) of an f32: x * 2^n, rounded as the Zig rounds a result that falls below the normals.
fn ldexpf(x: f32, n: i32) -> f32 {
    const MANT: u32 = 23;
    let repr = x.to_bits();
    let sign_bit = repr & (1 << 31);
    if x.is_nan() || !x.is_finite() {
        return x;
    }
    let mut exponent = i32::try_from((repr << 1) >> (MANT + 1)).unwrap_or(0);
    if exponent == 0 {
        exponent += 8 - i32::try_from((repr << 1).leading_zeros()).unwrap_or(0);
    }
    let mantissa_mask: u32 = (1 << MANT) - 1;
    if n >= 0 {
        if n > 254 - exponent {
            return f32::from_bits(0x7f80_0000 | sign_bit);
        } else if exponent + n <= 0 {
            return f32::from_bits((repr << u32::try_from(n).unwrap_or(0)) | sign_bit);
        } else if exponent <= 0 {
            let mut result = u32::try_from(n + exponent).unwrap_or(0) << MANT;
            result |= (repr << u32::try_from(1 - exponent).unwrap_or(0)) & mantissa_mask;
            return f32::from_bits(result | sign_bit);
        }
        f32::from_bits(repr + (u32::try_from(n).unwrap_or(0) << MANT))
    } else {
        if n <= -exponent {
            if n < -(23 + exponent) {
                return f32::from_bits(sign_bit);
            }
            let shift = u32::try_from((-n).min(-(exponent + n) + 1)).unwrap_or(1);
            let exact_tie = repr.trailing_zeros() == shift - 1;
            let mut result = repr & mantissa_mask;
            result |= u32::from(exponent > 0) << MANT;
            result >>= shift - 1;
            result = ((result + 1) >> 1) & !u32::from(exact_tie);
            return f32::from_bits(result | sign_bit);
        }
        f32::from_bits(repr - (u32::try_from(-n).unwrap_or(0) << MANT))
    }
}

/// compiler_rt's expf (exp.zig).
#[allow(clippy::excessive_precision)]
pub fn expf(x_: f32) -> f32 {
    // exp.zig's constants, written as it writes them (each rounded to f32 once)
    let half = [0.5f32, -0.5];
    let ln2hi: f32 = 6.931_457_519_5e-1;
    let ln2lo: f32 = 1.428_606_765_3e-6;
    let invln2: f32 = 1.442_695_021_6e+0;
    let p1: f32 = 1.666_662_544_0e-1;
    let p2: f32 = -2.766_733_290_6e-3;
    let mut x = x_;
    let mut hx = x.to_bits();
    let sign: i32 = i32::from(hx >> 31 == 1);
    hx &= 0x7FFF_FFFF;
    if x.is_nan() {
        return x;
    }
    if hx >= 0x42AE_AC50 {
        if hx > 0x7F80_0000 {
            return x;
        }
        if hx >= 0x42b1_7218 && sign == 0 {
            return x * f32::from_bits(0x7F00_0000); // 0x1.0p127
        }
        if sign != 0 && hx >= 0x42CF_F1B5 {
            return 0.0;
        }
    }
    let k: i32;
    let hi: f32;
    let lo: f32;
    if hx > 0x3EB1_7218 {
        if hx > 0x3F85_1592 {
            let idx = usize::from(sign != 0);
            // |invln2 * x + half| < 150 here: the cut cannot fail
            k = i32::try_from(stz_seam::exact_i64(f64::from(invln2 * x + half[idx]).trunc()).unwrap_or(0)).unwrap_or(0);
        } else {
            k = 1 - sign - sign;
        }
        let fk = fi32(k);
        hi = x - fk * ln2hi;
        lo = fk * ln2lo;
        x = hi - lo;
    } else if hx > 0x3900_0000 {
        k = 0;
        hi = x;
        lo = 0.0;
    } else {
        return 1.0 + x;
    }
    let xx = x * x;
    let c = x - xx * (p1 + xx * p2);
    let y = 1.0 + (x * c / (2.0 - c) - lo + hi);
    if k == 0 { y } else { ldexpf(y, k) }
}

fn k_cosdf(x: f64) -> f32 {
    let c0 = f64::from_bits(0xBFDF_FFFF_FD0C_5E81);
    let c1 = f64::from_bits(0x3FA5_5553_E105_3A42);
    let c2 = f64::from_bits(0xBF56_C087_E80F_1E27);
    let c3 = f64::from_bits(0x3EF9_9342_E0EE_5069);
    let z = x * x;
    let w = z * z;
    let r = c2 + z * c3;
    f32_of(((1.0 + z * c0) + w * c1) + (w * z) * r)
}

fn k_sindf(x: f64) -> f32 {
    let s1 = f64::from_bits(0xBFC5_5555_54CB_AC77);
    let s2 = f64::from_bits(0x3F81_1110_896E_FBB2);
    let s3 = f64::from_bits(0xBF2A_00F9_E2CA_E774);
    let s4 = f64::from_bits(0x3EC6_CD87_8C3B_46A7);
    let z = x * x;
    let w = z * z;
    let r = s3 + z * s4;
    let s = z * x;
    f32_of((x + s * (s1 + z * s2)) + s * w * r)
}

fn k_tandf(x: f64, odd: bool) -> f32 {
    let t = [
        f64::from_bits(0x3FD5_554D_3418_C99F), // 0.333331395030791399758
        f64::from_bits(0x3FC1_12FD_3899_9F72), // 0.133392002712976742718
        f64::from_bits(0x3FAB_54C9_1D86_5AFE), // 0.0533812378445670393523
        f64::from_bits(0x3F99_1DF3_908C_33CE), // 0.0245283181166547278873
        f64::from_bits(0x3F68_5DAD_FCEC_F44E), // 0.00297435743359967304927
        f64::from_bits(0x3F83_62B9_BF97_1BCD), // 0.00946564784943673166728
    ];
    let z = x * x;
    let r = t[4] + z * t[5];
    let tt = t[2] + z * t[3];
    let w = z * z;
    let s = z * x;
    let u = t[0] + z * t[1];
    let r0 = (x + s * u) + (s * w) * (tt + w * r);
    f32_of(if odd { -1.0 / r0 } else { r0 })
}

const PIO2: [f64; 4] = [
    std::f64::consts::FRAC_PI_2,
    std::f64::consts::PI,
    3.0 * std::f64::consts::FRAC_PI_2,
    std::f64::consts::TAU,
];

/// compiler_rt's tanf (tan.zig), for |x| <= 9*pi/4.
pub fn tanf(x: f32) -> f32 {
    let ix = x.to_bits() & 0x7fff_ffff;
    let sign = x.to_bits() >> 31 == 1;
    let xd = f64::from(x);
    if ix <= 0x3f49_0fda {
        if ix < 0x3980_0000 {
            return x;
        }
        return k_tandf(xd, false);
    }
    if ix <= 0x407b_53d1 {
        if ix <= 0x4016_cbe3 {
            return k_tandf(if sign { xd + PIO2[0] } else { xd - PIO2[0] }, true);
        }
        return k_tandf(if sign { xd + PIO2[1] } else { xd - PIO2[1] }, false);
    }
    if ix <= 0x40e2_31d5 {
        if ix <= 0x40af_eddf {
            return k_tandf(if sign { xd + PIO2[2] } else { xd - PIO2[2] }, true);
        }
        return k_tandf(if sign { xd + PIO2[3] } else { xd - PIO2[3] }, false);
    }
    x.tan()
}

/// compiler_rt's sinf (sin.zig), for |x| <= 9*pi/4.
pub fn sinf(x: f32) -> f32 {
    let ix = x.to_bits() & 0x7fff_ffff;
    let sign = x.to_bits() >> 31 == 1;
    let xd = f64::from(x);
    if ix <= 0x3f49_0fda {
        if ix < 0x3980_0000 {
            return x;
        }
        return k_sindf(xd);
    }
    if ix <= 0x407b_53d1 {
        if ix <= 0x4016_cbe3 {
            return if sign { -k_cosdf(xd + PIO2[0]) } else { k_cosdf(xd - PIO2[0]) };
        }
        return k_sindf(if sign { -(xd + PIO2[1]) } else { -(xd - PIO2[1]) });
    }
    if ix <= 0x40e2_31d5 {
        if ix <= 0x40af_eddf {
            return if sign { k_cosdf(xd + PIO2[2]) } else { -k_cosdf(xd - PIO2[2]) };
        }
        return k_sindf(if sign { xd + PIO2[3] } else { xd - PIO2[3] });
    }
    x.sin()
}

/// compiler_rt's cosf (cos.zig), for |x| <= 9*pi/4.
pub fn cosf(x: f32) -> f32 {
    let ix = x.to_bits() & 0x7fff_ffff;
    let sign = x.to_bits() >> 31 == 1;
    let xd = f64::from(x);
    if ix <= 0x3f49_0fda {
        if ix < 0x3980_0000 {
            return 1.0;
        }
        return k_cosdf(xd);
    }
    if ix <= 0x407b_53d1 {
        if ix > 0x4016_cbe3 {
            return -k_cosdf(if sign { xd + PIO2[1] } else { xd - PIO2[1] });
        }
        return if sign { k_sindf(xd + PIO2[0]) } else { k_sindf(PIO2[0] - xd) };
    }
    if ix <= 0x40e2_31d5 {
        if ix > 0x40af_eddf {
            return k_cosdf(if sign { xd + PIO2[3] } else { xd - PIO2[3] });
        }
        return if sign { k_sindf(-xd - PIO2[2]) } else { k_sindf(xd - PIO2[2]) };
    }
    x.cos()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_of_rounds_as_the_cast_does() {
        let xs = [0.0, -0.0, 1.0, 0.1, 1.0 / 3.0, 612.0, 1e-40, 3.4028236e38, 1e39, 16777217.0, f64::INFINITY];
        for x in xs {
            // the reference conversion, in a test only
            #[allow(clippy::cast_possible_truncation)]
            let want = x as f32;
            assert_eq!(f32_of(x).to_bits(), want.to_bits(), "{x}");
        }
        assert!(f32_of(f64::NAN).is_nan());
    }

    #[test]
    fn cuts_go_toward_zero_and_stop_where_the_zig_stops() {
        assert_eq!(cut_i64(-2.9, "x").ok(), Some(-2));
        assert_eq!(cut_usize(7.99, "x").ok(), Some(7));
        assert!(cut_usize(-1.0, "x").is_err());
        assert!(cut_usize(f64::NAN, "x").is_err());
        assert!(cut_u8(256.0, "x").is_err());
        assert_eq!(cut_u8(255.5, "x").ok(), Some(255));
    }

    #[test]
    fn clamp_takes_the_upper_bound_for_nan() {
        assert_eq!(zclamp(f64::NAN, 0.0, 5.0), 5.0);
        assert_eq!(zclamp32(f32::NAN, 1.0, 8.0), 8.0);
        assert_eq!(zclamp(-3.0, 0.0, 5.0), 0.0);
        assert_eq!(zclamp(f64::INFINITY, 0.0, 5.0), 5.0);
    }

    #[test]
    fn the_small_angle_functions_match_the_ported_kernels_at_known_points() {
        // tan(0) = 0, sin(0) = 0, cos(0) = 1; tiny arguments answer themselves (or 1)
        assert_eq!(tanf(0.0), 0.0);
        assert_eq!(sinf(1e-5), 1e-5);
        assert_eq!(cosf(1e-5), 1.0);
        // within a few units of the last place of the true values
        let a: f32 = 0.05;
        assert!((f64::from(tanf(a)) - 0.05f64.tan()).abs() < 1e-8);
        assert!((f64::from(sinf(a)) - 0.05f64.sin()).abs() < 1e-8);
        assert!((f64::from(cosf(a)) - 0.05f64.cos()).abs() < 1e-7);
        assert!((f64::from(expf(-0.347_222_24)) - (-0.347_222_24f64).exp()).abs() < 1e-7);
        assert!((f64::from(expf(-5.555_556)) - (-5.555_556f64).exp()).abs() < 1e-8);
        assert_eq!(expf(0.0), 1.0);
    }
}
