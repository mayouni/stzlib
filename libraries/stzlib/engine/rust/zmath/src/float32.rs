//! The f32 functions of compiler_rt as Zig 0.15.2 runs them (lib/compiler_rt/tan.zig, sin.zig, cos.zig, trig.zig,
//! exp.zig; ports of musl), with `f32_of`, Zig's @floatCast from f64 to f32. Moved here from neural part F2's num.rs
//! (ZMATH-SHARED-01). `tanf`, `sinf` and `cosf` are ported for |x| <= 9*pi/4, the arguments compiler_rt reduces
//! without its large-argument reduction; above that they answer Rust's own value. Every caller today stays within
//! 0.055 radians; a caller that needs more first ports rem_pio2f here.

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
        let fk = f32_of(f64::from(k));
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

// ---- the f32 functions the gpu group's WGSL interpreter calls (stzlib-rust, 2026-12-17) -----------------------------
//
// compiler_rt's logf (log.zig) and std.math's atan, atan2, asin, acos, expm1, tanh and pow on an f32 (lib/std/math),
// Zig 0.15.2, line for line, checked against vectors printed by a Zig reference program (`vectors32`).

/// compiler_rt's logf (log.zig): Zig's `@log` on an f32.
pub fn logf(x_: f32) -> f32 {
    const LN2_HI: f32 = 6.9313812256e-01;
    const LN2_LO: f32 = 9.0580006145e-06;
    const LG1: f32 = f32::from_bits(0x3f2a_aaaa); // 0xaaaaaa.0p-24
    const LG2: f32 = f32::from_bits(0x3ecc_ce13); // 0xccce13.0p-25
    const LG3: f32 = f32::from_bits(0x3e91_e9ee); // 0x91e9ee.0p-25
    const LG4: f32 = f32::from_bits(0x3e78_9e26); // 0xf89e26.0p-26
    let mut x = x_;
    let mut ix = x.to_bits();
    let mut k: i32 = 0;
    if ix < 0x0080_0000 || ix >> 31 != 0 {
        if ix << 1 == 0 {
            return f32::NEG_INFINITY;
        }
        if ix >> 31 != 0 {
            return f32::NAN;
        }
        k -= 25;
        x *= f32::from_bits(0x4c00_0000); // 0x1.0p25
        ix = x.to_bits();
    } else if ix >= 0x7f80_0000 {
        return x;
    } else if ix == 0x3f80_0000 {
        return 0.0;
    }
    ix += 0x3f80_0000 - 0x3f35_04f3;
    k += i32::try_from(ix >> 23).unwrap_or(0) - 0x7f;
    ix = (ix & 0x007f_ffff) + 0x3f35_04f3;
    x = f32::from_bits(ix);
    let f = x - 1.0;
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * LG4);
    let t2 = z * (LG1 + w * LG3);
    let r = t2 + t1;
    let hfsq = 0.5 * f * f;
    let dk = f32_from_i32(k);
    s * (hfsq + r) + dk * LN2_LO - hfsq + f + dk * LN2_HI
}

/// @floatFromInt into an f32: the nearest f32, as Zig rounds an i32 (every caller's value is small and exact).
fn f32_from_i32(k: i32) -> f32 {
    f32_of(f64::from(k))
}

/// std.math.atan on an f32 (atan.zig's atan32).
pub fn atanf(x_: f32) -> f32 {
    const ATANHI: [f32; 4] = [4.6364760399e-01, 7.8539812565e-01, 9.8279368877e-01, 1.5707962513e+00];
    const ATANLO: [f32; 4] = [5.0121582440e-09, 3.7748947079e-08, 3.4473217170e-08, 7.5497894159e-08];
    const AT: [f32; 5] = [3.3333328366e-01, -1.9999158382e-01, 1.4253635705e-01, -1.0648017377e-01, 6.1687607318e-02];
    let mut x = x_;
    let mut ix = x.to_bits();
    let sign = ix >> 31;
    ix &= 0x7fff_ffff;
    if ix >= 0x4c80_0000 {
        if x.is_nan() {
            return x;
        }
        let z = ATANHI[3] + f32::from_bits(0x0380_0000); // 0x1.0p-120
        return if sign != 0 { -z } else { z };
    }
    let id: Option<usize>;
    if ix < 0x3ee0_0000 {
        if ix < 0x3980_0000 {
            return x;
        }
        id = None;
    } else {
        x = x.abs();
        if ix < 0x3f98_0000 {
            if ix < 0x3f30_0000 {
                id = Some(0);
                x = (2.0 * x - 1.0) / (2.0 + x);
            } else {
                id = Some(1);
                x = (x - 1.0) / (x + 1.0);
            }
        } else if ix < 0x401c_0000 {
            id = Some(2);
            x = (x - 1.5) / (1.0 + 1.5 * x);
        } else {
            id = Some(3);
            x = -1.0 / x;
        }
    }
    let z = x * x;
    let w = z * z;
    let s1 = z * (AT[0] + w * (AT[2] + w * AT[4]));
    let s2 = w * (AT[1] + w * AT[3]);
    match id {
        Some(i) => {
            let zz = ATANHI[i] - ((x * (s1 + s2) - ATANLO[i]) - x);
            if sign != 0 { -zz } else { zz }
        }
        None => x - x * (s1 + s2),
    }
}

/// std.math.atan2 on an f32 (atan2.zig's atan2_32), y first as the Zig takes it.
pub fn atan2f(y: f32, x: f32) -> f32 {
    const PI: f32 = 3.1415927410e+00;
    const PI_LO: f32 = -8.7422776573e-08;
    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    let mut ix = x.to_bits();
    let mut iy = y.to_bits();
    if ix == 0x3f80_0000 {
        return atanf(y);
    }
    let m = ((iy >> 31) & 1) | ((ix >> 30) & 2);
    ix &= 0x7fff_ffff;
    iy &= 0x7fff_ffff;
    if iy == 0 {
        return match m {
            0 | 1 => y,
            2 => PI,
            _ => -PI,
        };
    }
    if ix == 0 {
        return if m & 1 != 0 { -PI / 2.0 } else { PI / 2.0 };
    }
    if ix == 0x7f80_0000 {
        if iy == 0x7f80_0000 {
            return match m {
                0 => PI / 4.0,
                1 => -PI / 4.0,
                2 => 3.0 * PI / 4.0,
                _ => -3.0 * PI / 4.0,
            };
        }
        return match m {
            0 => 0.0,
            1 => -0.0,
            2 => PI,
            _ => -PI,
        };
    }
    if ix + (26 << 23) < iy || iy == 0x7f80_0000 {
        return if m & 1 != 0 { -PI / 2.0 } else { PI / 2.0 };
    }
    let z = if (m & 2) != 0 && iy + (26 << 23) < ix { 0.0 } else { atanf((y / x).abs()) };
    match m {
        0 => z,
        1 => -z,
        2 => PI - (z - PI_LO),
        _ => (z - PI_LO) - PI,
    }
}

fn asin_r32(z: f32) -> f32 {
    const PS0: f32 = 1.6666586697e-01;
    const PS1: f32 = -4.2743422091e-02;
    const PS2: f32 = -8.6563630030e-03;
    const QS1: f32 = -7.0662963390e-01;
    let p = z * (PS0 + z * (PS1 + z * PS2));
    let q = 1.0 + z * QS1;
    p / q
}

const TINY32: f32 = f32::from_bits(0x0380_0000); // 0x1.0p-120

/// std.math.asin on an f32 (asin.zig's asin32).
pub fn asinf(x: f32) -> f32 {
    // a comptime_float, coerced to f32 where it meets one
    const PIO2: f32 = 1.570796326794896558e+00;
    let hx = x.to_bits();
    let ix = hx & 0x7fff_ffff;
    if ix >= 0x3f80_0000 {
        if ix == 0x3f80_0000 {
            return x * PIO2 + TINY32;
        }
        return f32::NAN;
    }
    if ix < 0x3f00_0000 {
        if ix < 0x3980_0000 && ix >= 0x0080_0000 {
            return x;
        }
        return x + x * asin_r32(x * x);
    }
    let z = (1.0 - x.abs()) * 0.5;
    let s = z.sqrt();
    let fx = PIO2 - 2.0 * (s + s * asin_r32(z));
    if hx >> 31 != 0 { -fx } else { fx }
}

/// std.math.acos on an f32 (acos.zig's acos32).
pub fn acosf(x: f32) -> f32 {
    const PIO2_HI: f32 = 1.5707962513e+00;
    const PIO2_LO: f32 = 7.5497894159e-08;
    let hx = x.to_bits();
    let ix = hx & 0x7fff_ffff;
    if ix >= 0x3f80_0000 {
        if ix == 0x3f80_0000 {
            return if hx >> 31 != 0 { 2.0 * PIO2_HI + TINY32 } else { 0.0 };
        }
        return f32::NAN;
    }
    if ix < 0x3f00_0000 {
        if ix <= 0x3280_0000 {
            return PIO2_HI + TINY32;
        }
        return PIO2_HI - (x - (PIO2_LO - x * asin_r32(x * x)));
    }
    if hx >> 31 != 0 {
        let z = (1.0 + x) * 0.5;
        let s = z.sqrt();
        let w = asin_r32(z) * s - PIO2_LO;
        return 2.0 * (PIO2_HI - (s + w));
    }
    let z = (1.0 - x) * 0.5;
    let s = z.sqrt();
    let df = f32::from_bits(s.to_bits() & 0xffff_f000);
    let c = (z - df * df) / (s + df);
    let w = asin_r32(z) * s + c;
    2.0 * (df + w)
}

/// std.math.expm1 on an f32 (expm1.zig's expm1_32).
pub fn expm1f(x_: f32) -> f32 {
    if x_.is_nan() {
        return f32::NAN;
    }
    const O_THRESHOLD: f32 = 8.8721679688e+01;
    const LN2_HI: f32 = 6.9313812256e-01;
    const LN2_LO: f32 = 9.0580006145e-06;
    const INVLN2: f32 = 1.4426950216e+00;
    const Q1: f32 = -3.3333212137e-2;
    const Q2: f32 = 1.5807170421e-3;
    let mut x = x_;
    let ux = x.to_bits();
    let hx = ux & 0x7fff_ffff;
    let sign = ux >> 31;
    if x == f32::NEG_INFINITY {
        return -1.0;
    }
    if hx >= 0x4195_b844 {
        if hx > 0x7f80_0000 {
            return x;
        }
        if sign != 0 {
            return -1.0;
        }
        if x > O_THRESHOLD {
            x *= f32::from_bits(0x7f00_0000); // 0x1.0p127
            return x;
        }
    }
    let mut c: f32 = 0.0;
    let k: i32;
    if hx > 0x3eb1_7218 {
        let (hi, lo);
        if hx < 0x3f85_1592 {
            if sign == 0 {
                hi = x - LN2_HI;
                lo = LN2_LO;
                k = 1;
            } else {
                hi = x + LN2_HI;
                lo = -LN2_LO;
                k = -1;
            }
        } else {
            let mut kf = INVLN2 * x;
            if sign != 0 {
                kf -= 0.5;
            } else {
                kf += 0.5;
            }
            k = i32_from_f32(kf);
            let t = f32_from_i32(k);
            hi = x - t * LN2_HI;
            lo = t * LN2_LO;
        }
        x = hi - lo;
        c = (hi - x) - lo;
    } else if hx < 0x3300_0000 {
        return x;
    } else {
        k = 0;
    }
    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = 1.0 + hxs * (Q1 + hxs * Q2);
    let t = 3.0 - r1 * hfx;
    let mut e = hxs * ((r1 - t) / (6.0 - x * t));
    if k == 0 {
        return x - (x * e - hxs);
    }
    e = x * (e - c) - c;
    e -= hxs;
    if k == -1 {
        return 0.5 * (x - e) - 0.5;
    }
    if k == 1 {
        if x < -0.25 {
            return -2.0 * (e - (x + 0.5));
        }
        return 1.0 + 2.0 * (x - e);
    }
    // k is inside -25..=128 here: 0x7f + k and 0x7f - k fit 8 bits shifted into place
    let twopk = f32::from_bits(u32::try_from(0x7f_i32.wrapping_add(k)).unwrap_or(0) << 23);
    if !(0..=56).contains(&k) {
        let mut y = x - e + 1.0;
        if k == 128 {
            y = y * 2.0 * f32::from_bits(0x7f00_0000);
        } else {
            y *= twopk;
        }
        return y - 1.0;
    }
    let uf = f32::from_bits(u32::try_from(0x7f_i32.wrapping_sub(k)).unwrap_or(0) << 23);
    if k < 23 { (x - e + (1.0 - uf)) * twopk } else { (x - (e + uf) + 1.0) * twopk }
}

/// @intFromFloat into an i32 of an f32 the caller has bounded: cut toward zero.
fn i32_from_f32(v: f32) -> i32 {
    stz_seam::exact_i64(f64::from(v.trunc())).and_then(|i| i32::try_from(i).ok()).unwrap_or(0)
}

/// std.math.tanh on an f32 (tanh.zig's tanh32).
pub fn tanhf(x: f32) -> f32 {
    let u = x.to_bits();
    let ux = u & 0x7fff_ffff;
    let ax = f32::from_bits(ux);
    let sign = (u >> 31) != 0;
    let t: f32;
    if ux > 0x3f0c_9f54 {
        if ux > 0x4120_0000 {
            t = 1.0 + 0.0 / x;
        } else {
            let e = expm1f(2.0 * ax);
            t = 1.0 - 2.0 / (e + 2.0);
        }
    } else if ux > 0x3e82_c578 {
        let e = expm1f(2.0 * ax);
        t = e / (e + 2.0);
    } else if ux >= 0x0080_0000 {
        let e = expm1f(-2.0 * ax);
        t = -e / (e + 2.0);
    } else {
        t = ax;
    }
    if sign { -t } else { t }
}

/// std.math.frexp of an f32: x = m * 2^e with 0.5 <= |m| < 1 (exact), for a finite x that is not zero.
fn frexpf(x: f32) -> (f32, i32) {
    let mut bits = x.to_bits();
    let mut e = i32::try_from((bits >> 23) & 0xff).unwrap_or(0);
    let mut adjust = 0;
    if e == 0 {
        // a subnormal, scaled exactly into the normals
        bits = (x * f32::from_bits(0x4c00_0000)).to_bits(); // 2^25
        e = i32::try_from((bits >> 23) & 0xff).unwrap_or(0);
        adjust = 25;
    }
    let m = f32::from_bits((bits & 0x807f_ffff) | (126 << 23));
    (m, e - 126 - adjust)
}

/// pow.zig's isOddInteger, which takes an f64 (an f32 widens exactly).
fn is_odd_integer(x: f64) -> bool {
    if x.abs() >= 9_007_199_254_740_992.0 {
        return false;
    }
    let ipart = x.trunc();
    x - ipart == 0.0 && stz_seam::exact_i64(ipart).is_some_and(|i| i & 1 == 1)
}

/// std.math.pow(f32, x, y) (pow.zig): pow's special cases, the integer part of y by repeated squaring of x's
/// significand, the fractional part through expf and logf.
pub fn powf(x: f32, y: f32) -> f32 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f32::NAN;
    }
    if y == 1.0 {
        return x;
    }
    if x == 0.0 {
        if y < 0.0 {
            return if is_odd_integer(f64::from(y)) { f32::INFINITY.copysign(x) } else { f32::INFINITY };
        }
        return if is_odd_integer(f64::from(y)) { x } else { 0.0 };
    }
    if y.is_infinite() {
        if x == -1.0 {
            return 1.0;
        }
        return if (x.abs() < 1.0) == (y == f32::INFINITY) { 0.0 } else { f32::INFINITY };
    }
    if x.is_infinite() {
        if x == f32::NEG_INFINITY {
            return powf(1.0 / x, -y);
        }
        if y < 0.0 {
            return 0.0;
        }
        if y > 0.0 {
            return f32::INFINITY;
        }
    }
    if y == 0.5 {
        return x.sqrt();
    }
    if y == -0.5 {
        return 1.0 / x.sqrt();
    }
    let ay = y.abs();
    let mut yi = ay.trunc();
    let mut yf = ay - yi;
    if yf != 0.0 && x < 0.0 {
        return f32::NAN;
    }
    if yi >= 2_147_483_648.0 {
        // 1 << 31
        return expf(y * logf(x));
    }
    let mut a1: f32 = 1.0;
    let mut ae: i32 = 0;
    if yf != 0.0 {
        if yf > 0.5 {
            yf -= 1.0;
            yi += 1.0;
        }
        a1 = expf(yf * logf(x));
    }
    let (mut x1, mut xe) = frexpf(x);
    let mut i: i32 = i32_from_f32(yi);
    const OVERFLOW_SHIFT: i32 = 8 + 1; // floatExponentBits(f32) + 1
    while i != 0 {
        if xe < -(1 << OVERFLOW_SHIFT) || (1 << OVERFLOW_SHIFT) < xe {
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
    if y < 0.0 {
        a1 = 1.0 / a1;
        ae = -ae;
    }
    ldexpf(a1, ae)
}

#[cfg(test)]
#[path = "vectors32.rs"]
mod vectors32;

#[cfg(test)]
mod parity32 {
    use super::{acosf, asinf, atan2f, atanf, expm1f, logf, powf, tanhf};

    #[test]
    fn the_f32_functions_answer_the_zigs_bits() {
        let same = |a: f32, b: u32| a.to_bits() == b || (a.is_nan() && f32::from_bits(b).is_nan());
        let mut n = 0;
        for r in super::vectors32::F32 {
            let (x, y) = (f32::from_bits(r[0]), f32::from_bits(r[1]));
            let got = [logf(x), atanf(x), atan2f(x, y), asinf(x), acosf(x), expm1f(x), tanhf(x), powf(x.abs(), y)];
            let names = ["log", "atan", "atan2", "asin", "acos", "expm1", "tanh", "pow"];
            for k in 0..8 {
                assert!(same(got[k], r[k + 2]), "{}({x:e}, {y:e}): {:#010x} against the Zig's {:#010x}", names[k], got[k].to_bits(), r[k + 2]);
                n += 1;
            }
        }
        assert_eq!(n, 4800);
    }
}
