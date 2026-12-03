//! The floating-point functions the image group's arithmetic goes through, as Zig 0.15.2 runs them, so an answer is the
//! Zig's to the last bit:
//!
//! * `cos`, `sin` (f64) and `cosf`, `sinf` (f32), `exp` and `log`: Zig's compiler_rt (lib/compiler_rt/cos.zig, sin.zig,
//!   trig.zig, rem_pio2.zig, rem_pio2f.zig, rem_pio2_large.zig, exp.zig, log.zig; ports of musl). The Zig stz_image.dll
//!   imports no cos, sin, exp or log from the C runtime (its import table names only acos and pow, which stb_truetype
//!   reaches), so `@cos`, `@sin`, `@exp` and `@log` are these; Rust's are the C runtime's, which may differ in the last
//!   bit;
//! * `pow`, `ldexp` and `frexp`: Zig's std.math (pow.zig, ldexp.zig, frexp.zig), Zig code compiled into the library;
//!   `exp`, `log`, `ldexp`, `frexp` and `pow` are copied from random/src/zmath.rs, where the random desk ported them.
//!
//! `@sqrt`, `@floor`, `@trunc`, `@round` and `@abs` are exact everywhere and are Rust's own.

fn hi32(bits: u64) -> u32 {
    u32::try_from(bits >> 32).unwrap_or(0)
}

/// compiler_rt's `log` (log.zig).
pub fn log(x_: f64) -> f64 {
    const LN2_HI: f64 = 6.931_471_803_691_238_164_90e-01;
    const LN2_LO: f64 = 1.908_214_929_270_587_700_02e-10;
    const LG1: f64 = 6.666_666_666_666_735_130e-01;
    const LG2: f64 = 3.999_999_999_940_941_908e-01;
    const LG3: f64 = 2.857_142_874_366_239_149e-01;
    const LG4: f64 = 2.222_219_843_214_978_396e-01;
    const LG5: f64 = 1.818_357_216_161_805_012e-01;
    const LG6: f64 = 1.531_383_769_920_937_332e-01;
    const LG7: f64 = 1.479_819_860_511_658_591e-01;

    let mut x = x_;
    let mut ix: u64 = x.to_bits();
    let mut hx: u32 = hi32(ix);
    let mut k: i32 = 0;

    if hx < 0x0010_0000 || hx >> 31 != 0 {
        if ix << 1 == 0 {
            return f64::NEG_INFINITY;
        }
        if hx >> 31 != 0 {
            return f64::NAN;
        }
        k -= 54;
        x *= 18_014_398_509_481_984.0; // 0x1p54
        hx = hi32(x.to_bits());
    } else if hx >= 0x7FF0_0000 {
        return x;
    } else if hx == 0x3FF0_0000 && ix << 32 == 0 {
        return 0.0;
    }

    hx = hx.wrapping_add(0x3FF0_0000 - 0x3FE6_A09E);
    k += i32::try_from(hx >> 20).unwrap_or(0) - 0x3FF;
    hx = (hx & 0x000F_FFFF) + 0x3FE6_A09E;
    ix = (u64::from(hx) << 32) | (ix & 0xFFFF_FFFF);
    x = f64::from_bits(ix);

    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    let dk = f64::from(k);
    s * (hfsq + r) + dk * LN2_LO - hfsq + f + dk * LN2_HI
}

/// compiler_rt's `exp` (exp.zig).
pub fn exp(x_: f64) -> f64 {
    const HALF: [f64; 2] = [0.5, -0.5];
    const LN2HI: f64 = 6.931_471_803_691_238_164_90e-01;
    const LN2LO: f64 = 1.908_214_929_270_587_700_02e-10;
    const INVLN2: f64 = 1.442_695_040_888_963_387_00e+00;
    const P1: f64 = 1.666_666_666_666_660_190_37e-01;
    const P2: f64 = -2.777_777_777_701_559_338_42e-03;
    const P3: f64 = 6.613_756_321_437_934_361_17e-05;
    const P4: f64 = -1.653_390_220_546_525_153_90e-06;
    const P5: f64 = 4.138_136_797_057_238_460_39e-08;

    let mut x = x_;
    let ux: u64 = x.to_bits();
    let mut hx = ux >> 32;
    let sign = usize::try_from(hx >> 31).unwrap_or(0);
    hx &= 0x7FFF_FFFF;

    if x.is_nan() {
        return x;
    }
    if hx >= 0x4086_232B {
        if hx > 0x7FF0_0000 {
            return x;
        }
        if x > 709.782_712_893_383_973_096 {
            return f64::INFINITY;
        }
        if x < -708.396_418_532_264_106_22 && x < -745.133_219_101_941_108_42 {
            return 0.0;
        }
    }

    let k: i32;
    let hi: f64;
    let lo: f64;
    if hx > 0x3FD6_2E42 {
        if hx > 0x3FF0_A2B2 {
            k = i32::try_from(stz_seam::exact_i64((INVLN2 * x + HALF[sign]).trunc()).unwrap_or(0)).unwrap_or(0);
        } else {
            let s = i32::try_from(sign).unwrap_or(0);
            k = 1 - s - s;
        }
        let dk = f64::from(k);
        hi = x - dk * LN2HI;
        lo = dk * LN2LO;
        x = hi - lo;
    } else if hx > 0x3E30_0000 {
        k = 0;
        hi = x;
        lo = 0.0;
    } else {
        return 1.0 + x;
    }

    let xx = x * x;
    let c = x - xx * (P1 + xx * (P2 + xx * (P3 + xx * (P4 + xx * P5))));
    let y = 1.0 + (x * c / (2.0 - c) - lo + hi);
    if k == 0 { y } else { ldexp(y, k) }
}

/// std.math.ldexp (= scalbn) for f64, as ldexp.zig writes it.
pub fn ldexp(x: f64, n: i32) -> f64 {
    const MANTISSA_BITS: u32 = 52;
    const MAX_BIASED_EXPONENT: i32 = 2 * 1023;
    const MANTISSA_MASK: u64 = (1u64 << MANTISSA_BITS) - 1;
    let repr = x.to_bits();
    let sign_bit = repr & (1u64 << 63);
    if x.is_nan() || !x.is_finite() {
        return x;
    }
    let mut exponent = i32::try_from((repr << 1) >> (MANTISSA_BITS + 1)).unwrap_or(0);
    if exponent == 0 {
        exponent += 11 - i32::try_from((repr << 1).leading_zeros()).unwrap_or(64);
    }
    if n >= 0 {
        if n > MAX_BIASED_EXPONENT - exponent {
            return f64::from_bits(f64::INFINITY.to_bits() | sign_bit);
        } else if exponent + n <= 0 {
            return f64::from_bits((repr << u32::try_from(n).unwrap_or(0)) | sign_bit);
        } else if exponent <= 0 {
            let mut result = u64::try_from(n + exponent).unwrap_or(0) << MANTISSA_BITS;
            result |= (repr << u32::try_from(1 - exponent).unwrap_or(0)) & MANTISSA_MASK;
            return f64::from_bits(result | sign_bit);
        }
        return f64::from_bits(repr + (u64::try_from(n).unwrap_or(0) << MANTISSA_BITS));
    }
    if n <= -exponent {
        if n < -(52 + exponent) {
            return f64::from_bits(sign_bit);
        }
        let shift = u32::try_from((-n).min(-(exponent + n) + 1)).unwrap_or(1);
        let exact_tie = repr.trailing_zeros() == shift - 1;
        let mut result = repr & MANTISSA_MASK;
        result |= u64::from(exponent > 0) << MANTISSA_BITS;
        result >>= shift - 1;
        result = ((result + 1) >> 1) & !u64::from(exact_tie);
        return f64::from_bits(result | sign_bit);
    }
    f64::from_bits(repr - (u64::try_from(-n).unwrap_or(0) << MANTISSA_BITS))
}

/// std.math.frexp for f64.
pub fn frexp(x: f64) -> (f64, i32) {
    let v = x.to_bits();
    let e = (v >> 52) & 0x7ff;
    let m = v & ((1u64 << 52) - 1);
    let sign = v & (1u64 << 63);
    match e {
        0 => {
            if m == 0 {
                return (x, 0);
            }
            let offset = m.leading_zeros() - 12;
            let shift = offset + 1;
            let mm = (m << shift) & ((1u64 << 52) - 1);
            let bits = sign | (1022u64 << 52) | mm;
            let exponent = -1022 - i32::try_from(offset).unwrap_or(0);
            (f64::from_bits(bits), exponent)
        }
        0x7ff => (x, 0),
        _ => {
            let bits = (v & !(0x7ffu64 << 52)) | (1022u64 << 52);
            (f64::from_bits(bits), i32::try_from(e).unwrap_or(0) - 1022)
        }
    }
}

fn is_odd_integer(x: f64) -> bool {
    if x.abs() >= 9_007_199_254_740_992.0 {
        return false;
    }
    let ipart = x.trunc();
    x - ipart == 0.0 && stz_seam::exact_i64(ipart).is_some_and(|i| i & 1 == 1)
}

/// std.math.pow(f64, x, y), as pow.zig writes it.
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
            return if is_odd_integer(y) { f64::INFINITY.copysign(x) } else { f64::INFINITY };
        }
        return if is_odd_integer(y) { x } else { 0.0 };
    }
    if y.is_infinite() {
        if x == -1.0 {
            return 1.0;
        }
        return if (x.abs() < 1.0) == (y == f64::INFINITY) { 0.0 } else { f64::INFINITY };
    }
    if x.is_infinite() {
        if x == f64::NEG_INFINITY {
            return pow(1.0 / x, -y);
        }
        if y < 0.0 {
            return 0.0;
        }
        if y > 0.0 {
            return f64::INFINITY;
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
        return f64::NAN;
    }
    if yi >= 9_223_372_036_854_775_808.0 {
        return exp(y * log(x));
    }
    let mut a1: f64 = 1.0;
    let mut ae: i32 = 0;
    if yf != 0.0 {
        if yf > 0.5 {
            yf -= 1.0;
            yi += 1.0;
        }
        a1 = exp(yf * log(x));
    }
    let (mut x1, mut xe) = frexp(x);
    let mut i: i64 = stz_seam::exact_i64(yi).unwrap_or(0);
    const OVERFLOW_SHIFT: i32 = 11 + 1;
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
    ldexp(a1, ae)
}

// ---- trig.zig: the kernels on [-pi/4, pi/4]

fn k_cos(x: f64, y: f64) -> f64 {
    let c1 = f64::from_bits(0x3FA5_5555_5555_554C);
    let c2 = f64::from_bits(0xBF56_C16C_16C1_5177);
    let c3 = f64::from_bits(0x3EFA_01A0_19CB_1590);
    let c4 = f64::from_bits(0xBE92_7E4F_809C_52AD);
    let c5 = f64::from_bits(0x3E21_EE9E_BDB4_B1C4);
    let c6 = f64::from_bits(0xBDA8_FAE9_BE88_38D4);
    let z = x * x;
    let zs = z * z;
    let r = z * (c1 + z * (c2 + z * c3)) + zs * zs * (c4 + z * (c5 + z * c6));
    let hz = 0.5 * z;
    let w = 1.0 - hz;
    w + (((1.0 - w) - hz) + (z * r - x * y))
}

fn k_sin(x: f64, y: f64, iy: i32) -> f64 {
    let s1 = f64::from_bits(0xBFC5_5555_5555_5549);
    let s2 = f64::from_bits(0x3F81_1111_1110_F8A6);
    let s3 = f64::from_bits(0xBF2A_01A0_19C1_61D5);
    let s4 = f64::from_bits(0x3EC7_1DE3_57B1_FE7D);
    let s5 = f64::from_bits(0xBE5A_E5E6_8A2B_9CEB);
    let s6 = f64::from_bits(0x3DE5_D93A_5ACF_D57C);
    let z = x * x;
    let w = z * z;
    let r = s2 + z * (s3 + z * s4) + z * w * (s5 + z * s6);
    let v = z * x;
    if iy == 0 { x + v * (s1 + z * r) } else { x - ((z * (0.5 * y - v * r) - y) - v * s1) }
}

/// f64 to f32 as Zig's @floatCast: round to nearest.
#[allow(clippy::cast_possible_truncation)]
fn to_f32(v: f64) -> f32 {
    v as f32
}

fn k_cosdf(x: f64) -> f32 {
    let c0 = f64::from_bits(0xBFDF_FFFF_FD0C_5E81);
    let c1 = f64::from_bits(0x3FA5_5553_E105_3A42);
    let c2 = f64::from_bits(0xBF56_C087_E80F_1E27);
    let c3 = f64::from_bits(0x3EF9_9342_E0EE_5069);
    let z = x * x;
    let w = z * z;
    let r = c2 + z * c3;
    to_f32(((1.0 + z * c0) + w * c1) + (w * z) * r)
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
    to_f32((x + s * (s1 + z * s2)) + s * w * r)
}

// ---- rem_pio2.zig, rem_pio2f.zig, rem_pio2_large.zig

const TOINT: f64 = 6_755_399_441_055_744.0; // 1.5 / 2^-52
const INVPIO2: u64 = 0x3FE4_5F30_6DC9_C883;

fn i32_of(v: f64) -> i32 {
    // @intFromFloat to i32: every caller's value is whole (or truncated) and small
    i32::try_from(stz_seam::exact_i64(v.trunc()).unwrap_or(0)).unwrap_or(0)
}

fn rem_pio2_medium(ix: u32, x: f64, y: &mut [f64; 2]) -> i32 {
    let pio4 = f64::from_bits(0x3FE9_21FB_5444_2D18);
    let invpio2 = f64::from_bits(INVPIO2);
    let pio2_1 = f64::from_bits(0x3FF9_21FB_5440_0000);
    let pio2_1t = f64::from_bits(0x3DD0_B461_1A62_6331);
    let pio2_2 = f64::from_bits(0x3DD0_B461_1A60_0000);
    let pio2_2t = f64::from_bits(0x3BA3_198A_2E03_7073);
    let pio2_3 = f64::from_bits(0x3BA3_198A_2E00_0000);
    let pio2_3t = f64::from_bits(0x397B_839A_2520_49C1);
    let mut fnv = x * invpio2 + TOINT - TOINT;
    let mut n = i32_of(fnv);
    let mut r = x - fnv * pio2_1;
    let mut w = fnv * pio2_1t;
    if r - w < -pio4 {
        n -= 1;
        fnv -= 1.0;
        r = x - fnv * pio2_1;
        w = fnv * pio2_1t;
    } else if r - w > pio4 {
        n += 1;
        fnv += 1.0;
        r = x - fnv * pio2_1;
        w = fnv * pio2_1t;
    }
    y[0] = r - w;
    let mut ey = i32::try_from((y[0].to_bits() >> 52) & 0x7ff).unwrap_or(0);
    let ex = i32::try_from(ix >> 20).unwrap_or(0);
    if ex - ey > 16 {
        let mut t = r;
        w = fnv * pio2_2;
        r = t - w;
        w = fnv * pio2_2t - ((t - r) - w);
        y[0] = r - w;
        ey = i32::try_from((y[0].to_bits() >> 52) & 0x7ff).unwrap_or(0);
        if ex - ey > 49 {
            t = r;
            w = fnv * pio2_3;
            r = t - w;
            w = fnv * pio2_3t - ((t - r) - w);
            y[0] = r - w;
        }
    }
    y[1] = (r - y[0]) - w;
    n
}

fn rem_pio2(x: f64, y: &mut [f64; 2]) -> i32 {
    let pio2_1 = f64::from_bits(0x3FF9_21FB_5440_0000);
    let pio2_1t = f64::from_bits(0x3DD0_B461_1A62_6331);
    let ui = x.to_bits();
    let sign = ui >> 63 != 0;
    let ix = u32::try_from((ui >> 32) & 0x7fff_ffff).unwrap_or(0);
    // the small multiples of pi/2, k * pio2_1 and k * pio2_1t as the Zig computes them (2 * pio2_1 is exact)
    let near = |k: f64, y: &mut [f64; 2]| -> () {
        if !sign {
            let z = x - k * pio2_1;
            y[0] = z - k * pio2_1t;
            y[1] = (z - y[0]) - k * pio2_1t;
        } else {
            let z = x + k * pio2_1;
            y[0] = z + k * pio2_1t;
            y[1] = (z - y[0]) + k * pio2_1t;
        }
    };
    if ix <= 0x400f_6a7a {
        if (ix & 0xfffff) == 0x921fb {
            return rem_pio2_medium(ix, x, y);
        }
        if ix <= 0x4002_d97c {
            near(1.0, y);
            return if sign { -1 } else { 1 };
        }
        near(2.0, y);
        return if sign { -2 } else { 2 };
    }
    if ix <= 0x401c_463b {
        if ix <= 0x4015_fdbc {
            if ix == 0x4012_d97c {
                return rem_pio2_medium(ix, x, y);
            }
            near(3.0, y);
            return if sign { -3 } else { 3 };
        }
        if ix == 0x4019_21fb {
            return rem_pio2_medium(ix, x, y);
        }
        near(4.0, y);
        return if sign { -4 } else { 4 };
    }
    if ix < 0x4139_21fb {
        return rem_pio2_medium(ix, x, y);
    }
    if ix >= 0x7ff0_0000 {
        y[0] = x - x;
        y[1] = y[0];
        return 0;
    }
    let mut u = x.to_bits();
    u &= u64::MAX >> 12;
    u |= (0x3ffu64 + 23) << 52;
    let mut z = f64::from_bits(u);
    let mut tx = [0.0f64; 3];
    let mut i: usize = 0;
    while i < 2 {
        tx[i] = f64::from(i32_of(z));
        z = (z - tx[i]) * 16_777_216.0; // 0x1p24
        i += 1;
    }
    tx[i] = z;
    while tx[i] == 0.0 {
        i -= 1;
    }
    let mut ty = [0.0f64; 3];
    let e0 = i32::try_from(ix >> 20).unwrap_or(0) - (0x3ff + 23);
    let n = rem_pio2_large(&tx, &mut ty, e0, i32::try_from(i + 1).unwrap_or(1), 1);
    if sign {
        y[0] = -ty[0];
        y[1] = -ty[1];
        return -n;
    }
    y[0] = ty[0];
    y[1] = ty[1];
    n
}

fn rem_pio2f(x: f32, y: &mut f64) -> i32 {
    let pio4 = f64::from_bits(0x3FE9_21FB_6000_0000);
    let invpio2 = f64::from_bits(INVPIO2);
    let pio2_1 = f64::from_bits(0x3FF9_21FB_5000_0000);
    let pio2_1t = f64::from_bits(0x3E51_10B4_611A_6263);
    let mut ui = x.to_bits();
    let ix = ui & 0x7fff_ffff;
    if ix < 0x4dc9_0fdb {
        let xd = f64::from(x);
        let mut fnv = xd * invpio2 + TOINT - TOINT;
        let mut n = i32_of(fnv);
        *y = xd - fnv * pio2_1 - fnv * pio2_1t;
        if *y < -pio4 {
            n -= 1;
            fnv -= 1.0;
            *y = xd - fnv * pio2_1 - fnv * pio2_1t;
        } else if *y > pio4 {
            n += 1;
            fnv += 1.0;
            *y = xd - fnv * pio2_1 - fnv * pio2_1t;
        }
        return n;
    }
    if ix >= 0x7f80_0000 {
        *y = f64::from(x - x);
        return 0;
    }
    let sign = ui >> 31 != 0;
    let e0 = (ix >> 23) - (0x7f + 23);
    ui = ix - (e0 << 23);
    let tx = [f64::from(f32::from_bits(ui))];
    let mut ty = [0.0f64; 3];
    let n = rem_pio2_large(&tx, &mut ty, i32::try_from(e0).unwrap_or(0), 1, 0);
    if sign {
        *y = -ty[0];
        return -n;
    }
    *y = ty[0];
    n
}

const INIT_JK: [i32; 4] = [3, 4, 4, 6];

const IPIO2: [i32; 690] = [
    0xA2F983, 0x6E4E44, 0x1529FC, 0x2757D1, 0xF534DD, 0xC0DB62, 0x95993C, 0x439041, 0xFE5163, 0xABDEBB, 0xC561B7, 0x246E3A,
    0x424DD2, 0xE00649, 0x2EEA09, 0xD1921C, 0xFE1DEB, 0x1CB129, 0xA73EE8, 0x8235F5, 0x2EBB44, 0x84E99C, 0x7026B4, 0x5F7E41,
    0x3991D6, 0x398353, 0x39F49C, 0x845F8B, 0xBDF928, 0x3B1FF8, 0x97FFDE, 0x05980F, 0xEF2F11, 0x8B5A0A, 0x6D1F6D, 0x367ECF,
    0x27CB09, 0xB74F46, 0x3F669E, 0x5FEA2D, 0x7527BA, 0xC7EBE5, 0xF17B3D, 0x0739F7, 0x8A5292, 0xEA6BFB, 0x5FB11F, 0x8D5D08,
    0x560330, 0x46FC7B, 0x6BABF0, 0xCFBC20, 0x9AF436, 0x1DA9E3, 0x91615E, 0xE61B08, 0x659985, 0x5F14A0, 0x68408D, 0xFFD880,
    0x4D7327, 0x310606, 0x1556CA, 0x73A8C9, 0x60E27B, 0xC08C6B, 0x47C419, 0xC367CD, 0xDCE809, 0x2A8359, 0xC4768B, 0x961CA6,
    0xDDAF44, 0xD15719, 0x053EA5, 0xFF0705, 0x3F7E33, 0xE832C2, 0xDE4F98, 0x327DBB, 0xC33D26, 0xEF6B1E, 0x5EF89F, 0x3A1F35,
    0xCAF27F, 0x1D87F1, 0x21907C, 0x7C246A, 0xFA6ED5, 0x772D30, 0x433B15, 0xC614B5, 0x9D19C3, 0xC2C4AD, 0x414D2C, 0x5D000C,
    0x467D86, 0x2D71E3, 0x9AC69B, 0x006233, 0x7CD2B4, 0x97A7B4, 0xD55537, 0xF63ED7, 0x1810A3, 0xFC764D, 0x2A9D64, 0xABD770,
    0xF87C63, 0x57B07A, 0xE71517, 0x5649C0, 0xD9D63B, 0x3884A7, 0xCB2324, 0x778AD6, 0x23545A, 0xB91F00, 0x1B0AF1, 0xDFCE19,
    0xFF319F, 0x6A1E66, 0x615799, 0x47FBAC, 0xD87F7E, 0xB76522, 0x89E832, 0x60BFE6, 0xCDC4EF, 0x09366C, 0xD43F5D, 0xD7DE16,
    0xDE3B58, 0x929BDE, 0x2822D2, 0xE88628, 0x4D58E2, 0x32CAC6, 0x16E308, 0xCB7DE0, 0x50C017, 0xA71DF3, 0x5BE018, 0x34132E,
    0x621283, 0x014883, 0x5B8EF5, 0x7FB0AD, 0xF2E91E, 0x434A48, 0xD36710, 0xD8DDAA, 0x425FAE, 0xCE616A, 0xA4280A, 0xB499D3,
    0xF2A606, 0x7F775C, 0x83C2A3, 0x883C61, 0x78738A, 0x5A8CAF, 0xBDD76F, 0x63A62D, 0xCBBFF4, 0xEF818D, 0x67C126, 0x45CA55,
    0x36D9CA, 0xD2A828, 0x8D61C2, 0x77C912, 0x142604, 0x9B4612, 0xC459C4, 0x44C5C8, 0x91B24D, 0xF31700, 0xAD43D4, 0xE54929,
    0x10D5FD, 0xFCBE00, 0xCC941E, 0xEECE70, 0xF53E13, 0x80F1EC, 0xC3E7B3, 0x28F8C7, 0x940593, 0x3E71C1, 0xB3092E, 0xF3450B,
    0x9C1288, 0x7B20AB, 0x9FB52E, 0xC29247, 0x2F327B, 0x6D550C, 0x90A772, 0x1FE76B, 0x96CB31, 0x4A1679, 0xE27941, 0x89DFF4,
    0x9794E8, 0x84E6E2, 0x973199, 0x6BED88, 0x365F5F, 0x0EFDBB, 0xB49A48, 0x6CA467, 0x427271, 0x325D8D, 0xB8159F, 0x09E5BC,
    0x25318D, 0x3974F7, 0x1C0530, 0x010C0D, 0x68084B, 0x58EE2C, 0x90AA47, 0x02E774, 0x24D6BD, 0xA67DF7, 0x72486E, 0xEF169F,
    0xA6948E, 0xF691B4, 0x5153D1, 0xF20ACF, 0x339820, 0x7E4BF5, 0x6863B2, 0x5F3EDD, 0x035D40, 0x7F8985, 0x295255, 0xC06437,
    0x10D86D, 0x324832, 0x754C5B, 0xD4714E, 0x6E5445, 0xC1090B, 0x69F52A, 0xD56614, 0x9D0727, 0x50045D, 0xDB3BB4, 0xC576EA,
    0x17F987, 0x7D6B49, 0xBA271D, 0x296996, 0xACCCC6, 0x5414AD, 0x6AE290, 0x89D988, 0x50722C, 0xBEA404, 0x940777, 0x7030F3,
    0x27FC00, 0xA871EA, 0x49C266, 0x3DE064, 0x83DD97, 0x973FA3, 0xFD9443, 0x8C860D, 0xDE4131, 0x9D3992, 0x8C70DD, 0xE7B717,
    0x3BDF08, 0x2B3715, 0xA0805C, 0x93805A, 0x921110, 0xD8E80F, 0xAF806C, 0x4BFFDB, 0x0F9038, 0x761859, 0x15A562, 0xBBCB61,
    0xB989C7, 0xBD4010, 0x04F2D2, 0x277549, 0xF6B6EB, 0xBB22DB, 0xAA140A, 0x2F2689, 0x768364, 0x333B09, 0x1A940E, 0xAA3A51,
    0xC2A31D, 0xAEEDAF, 0x12265C, 0x4DC26D, 0x9C7A2D, 0x9756C0, 0x833F03, 0xF6F009, 0x8C402B, 0x99316D, 0x07B439, 0x15200C,
    0x5BC3D8, 0xC492F5, 0x4BADC6, 0xA5CA4E, 0xCD37A7, 0x36A9E6, 0x9492AB, 0x6842DD, 0xDE6319, 0xEF8C76, 0x528B68, 0x37DBFC,
    0xABA1AE, 0x3115DF, 0xA1AE00, 0xDAFB0C, 0x664D64, 0xB705ED, 0x306529, 0xBF5657, 0x3AFF47, 0xB9F96A, 0xF3BE75, 0xDF9328,
    0x3080AB, 0xF68C66, 0x15CB04, 0x0622FA, 0x1DE4D9, 0xA4B33D, 0x8F1B57, 0x09CD36, 0xE9424E, 0xA4BE13, 0xB52333, 0x1AAAF0,
    0xA8654F, 0xA5C1D2, 0x0F3F0B, 0xCD785B, 0x76F923, 0x048B7B, 0x721789, 0x53A6C6, 0xE26E6F, 0x00EBEF, 0x584A9B, 0xB7DAC4,
    0xBA66AA, 0xCFCF76, 0x1D02D1, 0x2DF1B1, 0xC1998C, 0x77ADC3, 0xDA4886, 0xA05DF7, 0xF480C6, 0x2FF0AC, 0x9AECDD, 0xBC5C3F,
    0x6DDED0, 0x1FC790, 0xB6DB2A, 0x3A25A3, 0x9AAF00, 0x9353AD, 0x0457B6, 0xB42D29, 0x7E804B, 0xA707DA, 0x0EAA76, 0xA1597B,
    0x2A1216, 0x2DB7DC, 0xFDE5FA, 0xFEDB89, 0xFDBE89, 0x6C76E4, 0xFCA906, 0x70803E, 0x156E85, 0xFF87FD, 0x073E28, 0x336761,
    0x86182A, 0xEABD4D, 0xAFE7B3, 0x6E6D8F, 0x396795, 0x5BBF31, 0x48D784, 0x16DF30, 0x432DC7, 0x356125, 0xCE70C9, 0xB8CB30,
    0xFD6CBF, 0xA200A4, 0xE46C05, 0xA0DD5A, 0x476F21, 0xD21262, 0x845CB9, 0x496170, 0xE0566B, 0x015299, 0x375550, 0xB7D51E,
    0xC4F133, 0x5F6E13, 0xE4305D, 0xA92E85, 0xC3B21D, 0x3632A1, 0xA4B708, 0xD4B1EA, 0x21F716, 0xE4698F, 0x77FF27, 0x80030C,
    0x2D408D, 0xA0CD4F, 0x99A520, 0xD3A2B3, 0x0A5D2F, 0x42F9B4, 0xCBDA11, 0xD0BE7D, 0xC1DB9B, 0xBD17AB, 0x81A2CA, 0x5C6A08,
    0x17552E, 0x550027, 0xF0147F, 0x8607E1, 0x640B14, 0x8D4196, 0xDEBE87, 0x2AFDDA, 0xB6256B, 0x34897B, 0xFEF305, 0x9EBFB9,
    0x4F6A68, 0xA82A4A, 0x5AC44F, 0xBCF82D, 0x985AD7, 0x95C7F4, 0x8D4D0D, 0xA63A20, 0x5F57A4, 0xB13F14, 0x953880, 0x0120CC,
    0x86DD71, 0xB6DEC9, 0xF560BF, 0x11654D, 0x6B0701, 0xACB08C, 0xD0C0B2, 0x485551, 0x0EFB1E, 0xC37295, 0x3B06A3, 0x3540C0,
    0x7BDC06, 0xCC45E0, 0xFA294E, 0xC8CAD6, 0x41F3E8, 0xDE647C, 0xD8649B, 0x31BED9, 0xC397A4, 0xD45877, 0xC5E369, 0x13DAF0,
    0x3C3ABA, 0x461846, 0x5F7555, 0xF5BDD2, 0xC6926E, 0x5D2EAC, 0xED440E, 0x423E1C, 0x87C461, 0xE9FD29, 0xF3D6E7, 0xCA7C22,
    0x35916F, 0xC5E008, 0x8DD7FF, 0xE26A6E, 0xC6FDB0, 0xC10893, 0x745D7C, 0xB2AD6B, 0x9D6ECD, 0x7B723E, 0x6A11C6, 0xA9CFF7,
    0xDF7329, 0xBAC9B5, 0x5100B7, 0x0DB2E2, 0x24BA74, 0x607DE5, 0x8AD874, 0x2C150D, 0x0C1881, 0x94667E, 0x162901, 0x767A9F,
    0xBEFDFD, 0xEF4556, 0x367ED9, 0x13D9EC, 0xB9BA8B, 0xFC97C4, 0x27A831, 0xC36EF1, 0x36C594, 0x56A8D8, 0xB5A8B4, 0x0ECCCF,
    0x2D8912, 0x34576F, 0x89562C, 0xE3CE99, 0xB920D6, 0xAA5E6B, 0x9C2A3E, 0xCC5F11, 0x4A0BFD, 0xFBF4E1, 0x6D3B8E, 0x2C86E2,
    0x84D4E9, 0xA9B4FC, 0xD1EEEF, 0xC9352E, 0x61392F, 0x442138, 0xC8D91B, 0x0AFC81, 0x6A4AFB, 0xD81C2F, 0x84B453, 0x8C994E,
    0xCC2254, 0xDC552A, 0xD6C6C0, 0x96190B, 0xB8701A, 0x649569, 0x605A26, 0xEE523F, 0x0F117F, 0x11B5F4, 0xF5CBFC, 0x2DBC34,
    0xEEBC34, 0xCC5DE8, 0x605EDD, 0x9B8E67, 0xEF3392, 0xB817C9, 0x9B5861, 0xBC57E1, 0xC68351, 0x103ED8, 0x4871DD, 0xDD1C2D,
    0xA118AF, 0x462C21, 0xD7F359, 0x987AD9, 0xC0549E, 0xFA864F, 0xFC0656, 0xAE79E5, 0x362289, 0x22AD38, 0xDC9367, 0xAAE855,
    0x382682, 0x9BE7CA, 0xA40D51, 0xB13399, 0x0ED7A9, 0x480569, 0xF0B265, 0xA7887F, 0x974C88, 0x36D1F9, 0xB39221, 0x4A827B,
    0x21CF98, 0xDC9F40, 0x5547DC, 0x3A74E1, 0x42EB67, 0xDF9DFE, 0x5FD45E, 0xA4677B, 0x7AACBA, 0xA2F655, 0x23882B, 0x55BA41,
    0x086E59, 0x862A21, 0x834739, 0xE6E389, 0xD49EE5, 0x40FB49, 0xE956FF, 0xCA0F1C, 0x8A59C5, 0x2BFA94, 0xC5C1D3, 0xCFC50F,
    0xAE5ADB, 0x86C547, 0x624385, 0x3B8621, 0x94792C, 0x876110, 0x7B4C2A, 0x1A2C80, 0x12BF43, 0x902688, 0x893C78, 0xE4C4A8,
    0x7BDBE5, 0xC23AC4, 0xEAF426, 0x8A67F7, 0xBF920D, 0x2BA365, 0xB1933D, 0x0B7CBD, 0xDC51A4, 0x63DD27, 0xDDE169, 0x19949A,
    0x9529A8, 0x28CE68, 0xB4ED09, 0x209F44, 0xCA984E, 0x638270, 0x237C7E, 0x32B90F, 0x8EF5A7, 0xE75614, 0x08F121, 0x2A9DB5,
    0x4D7E6F, 0x5119A5, 0xABF9B5, 0xD6DF82, 0x61DD96, 0x023616, 0x9F3AC4, 0xA1A283, 0x6DED72, 0x7A8D39, 0xA9B882, 0x5C326B,
    0x5B2746, 0xED3400, 0x7700D2, 0x55F4FC, 0x4D5901, 0x8071E0,
];

const PIO2: [u64; 8] = [
    0x3FF9_21FB_4000_0000,
    0x3E74_442D_0000_0000,
    0x3CF8_4698_8000_0000,
    0x3B78_CC51_6000_0000,
    0x39F0_1B83_8000_0000,
    0x387A_2520_4000_0000,
    0x36E3_8222_8000_0000,
    0x3569_F31D_0000_0000,
];

fn ix(v: i32) -> usize {
    usize::try_from(v).unwrap_or(0)
}

/// rem_pio2_large.zig (prec 0 and 1, the two its callers use).
fn rem_pio2_large(x: &[f64], y: &mut [f64], e0: i32, nx: i32, prec: usize) -> i32 {
    let mut iq = [0i32; 20];
    let mut f = [0.0f64; 20];
    let mut fq = [0.0f64; 20];
    let mut q = [0.0f64; 20];
    let jk = INIT_JK[prec];
    let jp = jk;
    let jx = nx - 1;
    let mut jv = (e0 - 3).div_euclid(24);
    if jv < 0 {
        jv = 0;
    }
    let mut q0 = e0 - 24 * (jv + 1);
    let mut j = jv - jx;
    let m = jx + jk;
    let mut i = 0;
    while i <= m {
        f[ix(i)] = if j < 0 { 0.0 } else { f64::from(IPIO2[ix(j)]) };
        i += 1;
        j += 1;
    }
    i = 0;
    while i <= jk {
        let mut fw = 0.0f64;
        j = 0;
        while j <= jx {
            fw += x[ix(j)] * f[ix(jx + i - j)];
            j += 1;
        }
        q[ix(i)] = fw;
        i += 1;
    }
    let mut jz = jk;
    loop {
        // recompute:
        i = 0;
        j = jz;
        let mut z = q[ix(jz)];
        while j > 0 {
            let fw = f64::from(i32_of(5.960_464_477_539_062_5e-8 * z)); // 0x1p-24
            iq[ix(i)] = i32_of(z - 16_777_216.0 * fw);
            z = q[ix(j - 1)] + fw;
            i += 1;
            j -= 1;
        }
        z = ldexp(z, q0);
        z -= 8.0 * (z * 0.125).floor();
        let mut n = i32_of(z);
        z -= f64::from(n);
        let mut ih = 0;
        if q0 > 0 {
            i = iq[ix(jz - 1)] >> (24 - q0);
            n += i;
            iq[ix(jz - 1)] -= i << (24 - q0);
            ih = iq[ix(jz - 1)] >> (23 - q0);
        } else if q0 == 0 {
            ih = iq[ix(jz - 1)] >> 23;
        } else if z >= 0.5 {
            ih = 2;
        }
        if ih > 0 {
            n += 1;
            let mut carry = 0;
            i = 0;
            while i < jz {
                j = iq[ix(i)];
                if carry == 0 {
                    if j != 0 {
                        carry = 1;
                        iq[ix(i)] = 0x0100_0000 - j;
                    }
                } else {
                    iq[ix(i)] = 0x00ff_ffff - j;
                }
                i += 1;
            }
            if q0 > 0 {
                match q0 {
                    1 => iq[ix(jz - 1)] &= 0x7f_ffff,
                    _ => iq[ix(jz - 1)] &= 0x3f_ffff,
                }
            }
            if ih == 2 {
                z = 1.0 - z;
                if carry != 0 {
                    z -= ldexp(1.0, q0);
                }
            }
        }
        if z == 0.0 {
            j = 0;
            i = jz - 1;
            while i >= jk {
                j |= iq[ix(i)];
                i -= 1;
            }
            if j == 0 {
                let mut k = 1;
                while iq[ix(jk - k)] == 0 {
                    k += 1;
                }
                i = jz + 1;
                while i <= jz + k {
                    f[ix(jx + i)] = f64::from(IPIO2[ix(jv + i)]);
                    let mut fw = 0.0f64;
                    j = 0;
                    while j <= jx {
                        fw += x[ix(j)] * f[ix(jx + i - j)];
                        j += 1;
                    }
                    q[ix(i)] = fw;
                    i += 1;
                }
                jz += k;
                continue;
            }
        }
        if z == 0.0 {
            jz -= 1;
            q0 -= 24;
            while iq[ix(jz)] == 0 {
                jz -= 1;
                q0 -= 24;
            }
        } else {
            z = ldexp(z, -q0);
            if z >= 16_777_216.0 {
                let fw = f64::from(i32_of(5.960_464_477_539_062_5e-8 * z));
                iq[ix(jz)] = i32_of(z - 16_777_216.0 * fw);
                jz += 1;
                q0 += 24;
                iq[ix(jz)] = i32_of(fw);
            } else {
                iq[ix(jz)] = i32_of(z);
            }
        }
        let mut fw = ldexp(1.0, q0);
        i = jz;
        while i >= 0 {
            q[ix(i)] = fw * f64::from(iq[ix(i)]);
            fw *= 5.960_464_477_539_062_5e-8;
            i -= 1;
        }
        i = jz;
        while i >= 0 {
            let mut fw2 = 0.0f64;
            let mut k = 0;
            while k <= jp && k <= jz - i {
                fw2 += f64::from_bits(PIO2[ix(k)]) * q[ix(i + k)];
                k += 1;
            }
            fq[ix(jz - i)] = fw2;
            i -= 1;
        }
        if prec == 0 {
            let mut fw3 = 0.0f64;
            i = jz;
            while i >= 0 {
                fw3 += fq[ix(i)];
                i -= 1;
            }
            y[0] = if ih == 0 { fw3 } else { -fw3 };
        } else {
            let mut fw3 = 0.0f64;
            i = jz;
            while i >= 0 {
                fw3 += fq[ix(i)];
                i -= 1;
            }
            y[0] = if ih == 0 { fw3 } else { -fw3 };
            fw3 = fq[0] - fw3;
            i = 1;
            while i <= jz {
                fw3 += fq[ix(i)];
                i += 1;
            }
            y[1] = if ih == 0 { fw3 } else { -fw3 };
        }
        return n & 7;
    }
}

// ---- cos.zig, sin.zig

/// compiler_rt's `cos`.
pub fn cos(x: f64) -> f64 {
    let ix = u32::try_from((x.to_bits() >> 32) & 0x7fff_ffff).unwrap_or(0);
    if ix <= 0x3fe9_21fb {
        if ix < 0x3e46_a09e {
            return 1.0;
        }
        return k_cos(x, 0.0);
    }
    if ix >= 0x7ff0_0000 {
        return x - x;
    }
    let mut y = [0.0f64; 2];
    let n = rem_pio2(x, &mut y);
    match n & 3 {
        0 => k_cos(y[0], y[1]),
        1 => -k_sin(y[0], y[1], 1),
        2 => -k_cos(y[0], y[1]),
        _ => k_sin(y[0], y[1], 1),
    }
}

/// compiler_rt's `sin`.
pub fn sin(x: f64) -> f64 {
    let ix = u32::try_from((x.to_bits() >> 32) & 0x7fff_ffff).unwrap_or(0);
    if ix <= 0x3fe9_21fb {
        if ix < 0x3e50_0000 {
            return x;
        }
        return k_sin(x, 0.0, 0);
    }
    if ix >= 0x7ff0_0000 {
        return x - x;
    }
    let mut y = [0.0f64; 2];
    let n = rem_pio2(x, &mut y);
    match n & 3 {
        0 => k_sin(y[0], y[1], 1),
        1 => k_cos(y[0], y[1]),
        2 => -k_sin(y[0], y[1], 1),
        _ => -k_cos(y[0], y[1]),
    }
}

const C1PIO2: u64 = 0x3FF9_21FB_5444_2D18;
const C2PIO2: u64 = 0x4009_21FB_5444_2D18;
const C3PIO2: u64 = 0x4012_D97C_7F33_21D2;
const C4PIO2: u64 = 0x4019_21FB_5444_2D18;

/// compiler_rt's `cosf`.
pub fn cosf(x: f32) -> f32 {
    let (p1, p2, p3, p4) = (f64::from_bits(C1PIO2), f64::from_bits(C2PIO2), f64::from_bits(C3PIO2), f64::from_bits(C4PIO2));
    let u = x.to_bits();
    let sign = u >> 31 != 0;
    let ix = u & 0x7fff_ffff;
    let xd = f64::from(x);
    if ix <= 0x3f49_0fda {
        if ix < 0x3980_0000 {
            return 1.0;
        }
        return k_cosdf(xd);
    }
    if ix <= 0x407b_53d1 {
        if ix > 0x4016_cbe3 {
            return -k_cosdf(if sign { xd + p2 } else { xd - p2 });
        }
        return if sign { k_sindf(xd + p1) } else { k_sindf(p1 - xd) };
    }
    if ix <= 0x40e2_31d5 {
        if ix > 0x40af_eddf {
            return k_cosdf(if sign { xd + p4 } else { xd - p4 });
        }
        return if sign { k_sindf(-xd - p3) } else { k_sindf(xd - p3) };
    }
    if ix >= 0x7f80_0000 {
        return x - x;
    }
    let mut y = 0.0f64;
    let n = rem_pio2f(x, &mut y);
    match n & 3 {
        0 => k_cosdf(y),
        1 => k_sindf(-y),
        2 => -k_cosdf(y),
        _ => k_sindf(y),
    }
}

/// compiler_rt's `sinf`.
pub fn sinf(x: f32) -> f32 {
    let (p1, p2, p3, p4) = (f64::from_bits(C1PIO2), f64::from_bits(C2PIO2), f64::from_bits(C3PIO2), f64::from_bits(C4PIO2));
    let u = x.to_bits();
    let sign = u >> 31 != 0;
    let ix = u & 0x7fff_ffff;
    let xd = f64::from(x);
    if ix <= 0x3f49_0fda {
        if ix < 0x3980_0000 {
            return x;
        }
        return k_sindf(xd);
    }
    if ix <= 0x407b_53d1 {
        if ix <= 0x4016_cbe3 {
            return if sign { -k_cosdf(xd + p1) } else { k_cosdf(xd - p1) };
        }
        return k_sindf(if sign { -(xd + p2) } else { -(xd - p2) });
    }
    if ix <= 0x40e2_31d5 {
        if ix <= 0x40af_eddf {
            return if sign { k_cosdf(xd + p3) } else { -k_cosdf(xd - p3) };
        }
        return k_sindf(if sign { xd + p4 } else { xd - p4 });
    }
    if ix >= 0x7f80_0000 {
        return x - x;
    }
    let mut y = 0.0f64;
    let n = rem_pio2f(x, &mut y);
    match n & 3 {
        0 => k_sindf(y),
        1 => k_cosdf(y),
        2 => k_sindf(-y),
        _ => -k_cosdf(y),
    }
}
