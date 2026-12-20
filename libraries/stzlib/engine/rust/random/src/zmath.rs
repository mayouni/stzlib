//! The floating-point functions random.zig's draws go through, as Zig 0.15.2 runs them, so a seeded draw is the Zig
//! draw to the last bit:
//!
//! * `log` and `exp`: Zig's compiler_rt (lib/compiler_rt/log.zig, exp.zig, ports of musl). The Zig engine library
//!   imports no log or exp from the C runtime, so `@log` and `@exp` are these; Rust's `ln` and `exp` are the C
//!   runtime's, and an independent check found them a last bit apart on draws that reach the ziggurat's tail;
//! * `log1p`, `ldexp`, `frexp`, `pow` and `lgamma`: Zig's std.math (lib/std/math/*.zig), Zig code compiled into the
//!   library, ported as written.
//!
//! `@sqrt`, `@floor`, `@trunc` and `@abs` are exact everywhere and are Rust's own.
use stz_zmath::ZigMath;

/// compiler_rt's `log` (log.zig). For a subnormal input it keeps the unscaled low 32 bits of `ix`, as log.zig does.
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
        // log(+-0) = -inf
        if ix << 1 == 0 {
            return f64::NEG_INFINITY;
        }
        // log(-#) = nan
        if hx >> 31 != 0 {
            return f64::NAN;
        }
        // subnormal, scale x
        k -= 54;
        x *= 18_014_398_509_481_984.0; // 0x1p54
        hx = hi32(x.to_bits());
    } else if hx >= 0x7FF0_0000 {
        return x;
    } else if hx == 0x3FF0_0000 && ix << 32 == 0 {
        return 0.0;
    }

    // x into [sqrt(2) / 2, sqrt(2)]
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

fn hi32(bits: u64) -> u32 {
    u32::try_from(bits >> 32).unwrap_or(0)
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
    // |x| >= 708.39 or nan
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

    // argument reduction
    let k: i32;
    let hi: f64;
    let lo: f64;
    if hx > 0x3FD6_2E42 {
        // |x| > 0.5 * ln2
        if hx > 0x3FF0_A2B2 {
            // |x| >= 1.5 * ln2: @intFromFloat truncates toward 0; the value is within i32 here (|x| < 746)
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
        // |x| > 2^-28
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

/// std.math.log1p for f64 (log1p.zig's log1p_64).
pub fn log1p(x: f64) -> f64 {
    const LN2_HI: f64 = 6.931_471_803_691_238_164_90e-01;
    const LN2_LO: f64 = 1.908_214_929_270_587_700_02e-10;
    const LG1: f64 = 6.666_666_666_666_735_130e-01;
    const LG2: f64 = 3.999_999_999_940_941_908e-01;
    const LG3: f64 = 2.857_142_874_366_239_149e-01;
    const LG4: f64 = 2.222_219_843_214_978_396e-01;
    const LG5: f64 = 1.818_357_216_161_805_012e-01;
    const LG6: f64 = 1.531_383_769_920_937_332e-01;
    const LG7: f64 = 1.479_819_860_511_658_591e-01;

    let ix: u64 = x.to_bits();
    let hx: u32 = hi32(ix);
    let mut k: i32 = 1;
    let mut c: f64 = 0.0;
    let mut f: f64 = 0.0;

    // 1 + x < sqrt(2)
    if hx < 0x3FDA_827A || hx >> 31 != 0 {
        // x <= -1.0
        if hx >= 0xBFF0_0000 {
            return if x == -1.0 { f64::NEG_INFINITY } else { f64::NAN };
        }
        // |x| < 2^-53
        if hx.wrapping_shl(1) < (0x3CA0_0000u32 << 1) {
            return x;
        }
        // sqrt(2) / 2- <= 1 + x < sqrt(2)+
        if hx <= 0xBFD2_BEC4 {
            k = 0;
            c = 0.0;
            f = x;
        }
    } else if hx >= 0x7FF0_0000 {
        return x;
    }

    if k != 0 {
        let uf = 1.0 + x;
        let hu = uf.to_bits();
        let mut iu = hi32(hu);
        iu = iu.wrapping_add(0x3FF0_0000 - 0x3FE6_A09E);
        k = i32::try_from(iu >> 20).unwrap_or(0) - 0x3FF;
        // correction to avoid underflow in c / u
        if k < 54 {
            c = if k >= 2 { 1.0 - (uf - x) } else { x - (uf - 1.0) };
            c /= uf;
        } else {
            c = 0.0;
        }
        // u into [sqrt(2)/2, sqrt(2)]
        iu = (iu & 0x000F_FFFF) + 0x3FE6_A09E;
        let iq = (u64::from(iu) << 32) | (hu & 0xFFFF_FFFF);
        f = f64::from_bits(iq) - 1.0;
    }

    let hfsq = 0.5 * f * f;
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    let dk = f64::from(k);
    s * (hfsq + r) + (dk * LN2_LO + c) - hfsq + f + dk * LN2_HI
}

/// std.math.ldexp (= scalbn) for f64, as ldexp.zig writes it: x * 2^n, rounded to nearest, ties to even, on underflow.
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

/// std.math.frexp for f64: a significand in [0.5, 1) and an exponent; 0 and the specials keep exponent 0.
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
            // subnormal: normalise the mantissa
            let offset = m.leading_zeros() - 12; // the zeros above the 52 mantissa bits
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
    // yi is whole and below 2^63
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

// ---- std.math.lgamma (gamma.zig, a port of musl's tgamma with its Lanczos series) -----------------------------------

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
    362_880.0,
    3_628_800.0,
    39_916_800.0,
    479_001_600.0,
    6_227_020_800.0,
    87_178_291_200.0,
    1_307_674_368_000.0,
    20_922_789_888_000.0,
    355_687_428_096_000.0,
    6_402_373_705_728_000.0,
    121_645_100_408_832_000.0,
    2_432_902_008_176_640_000.0,
    51_090_942_171_709_440_000.0,
];

const LANCZOS: f64 = 6.024_680_040_776_729_583_740_234_375;
const LANCZOS_MINUS_HALF: f64 = LANCZOS - 0.5;

#[allow(clippy::excessive_precision)]
fn series(abs: f64) -> f64 {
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
        0.0, 39916800.0, 120543840.0, 150917976.0, 105258076.0, 45995730.0, 13339535.0, 2637558.0, 357423.0, 32670.0, 1925.0,
        66.0, 1.0,
    ];
    let mut num: f64 = 0.0;
    let mut den: f64 = 0.0;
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

/// sin(pi x), as gamma.zig's sinpi; only the reflection for a negative argument reaches it, which random.zig never
/// gives (its arguments are k + 1 for k >= 0). Zig's @sin and @cos are compiler_rt's; these are Rust's.
fn sinpi(x: f64) -> f64 {
    let xmod2 = x.rem_euclid(2.0);
    let n = (stz_seam::exact_i64((4.0 * xmod2).trunc()).unwrap_or(0) + 1) / 2;
    let y = xmod2 - 0.5 * f64::from(i32::try_from(n).unwrap_or(0));
    match n {
        1 => (std::f64::consts::PI * y).zcos(),
        2 => -(std::f64::consts::PI * y).zsin(),
        3 => -(std::f64::consts::PI * y).zcos(),
        _ => (std::f64::consts::PI * y).zsin(),
    }
}

fn table_index(x: f64) -> usize {
    stz_seam::exact_i64(x).and_then(|i| usize::try_from(i).ok()).unwrap_or(0)
}

/// std.math.gamma for f64.
pub fn gamma(x: f64) -> f64 {
    if x == x.trunc() {
        if x < 0.0 {
            return f64::NAN;
        }
        if x == 0.0 {
            return 1.0 / x;
        }
        if x < 23.0 {
            return INTEGER_RESULT_TABLE[table_index(x)];
        }
    }
    if x < -184.0 {
        return if x.rem_euclid(2.0) > 1.0 { -0.0 } else { 0.0 };
    }
    if x > 172.0 {
        return f64::INFINITY;
    }
    let abs = x.abs();
    if abs < 5.551_115_123_125_783e-17 {
        // 0x1p-54
        return 1.0 / x;
    }
    let base = abs + LANCZOS_MINUS_HALF;
    let exponent = abs - 0.5;
    let e = if abs > LANCZOS_MINUS_HALF { base - abs - LANCZOS_MINUS_HALF } else { base - LANCZOS_MINUS_HALF - abs };
    let correction = LANCZOS * e / base;
    let initial = series(abs) * exp(-base);
    if x < 0.0 {
        let reflected = -std::f64::consts::PI / (abs * sinpi(abs) * initial);
        let corrected = reflected - reflected * correction;
        let half_pow = pow(base, -0.5 * exponent);
        corrected * half_pow * half_pow
    } else {
        let corrected = initial + initial * correction;
        let half_pow = pow(base, 0.5 * exponent);
        corrected * half_pow * half_pow
    }
}

/// std.math.lgamma for f64.
pub fn lgamma(x: f64) -> f64 {
    if x == x.trunc() {
        if x <= 0.0 {
            return f64::INFINITY;
        }
        if x < 23.0 {
            return log(INTEGER_RESULT_TABLE[table_index(x)]);
        }
        if x == f64::INFINITY {
            return x;
        }
    }
    let abs = x.abs();
    if abs < 5.551_115_123_125_783e-17 {
        return -log(abs);
    }
    if abs < 128.0 {
        return log(gamma(x).abs());
    }
    let log_base = log(abs + LANCZOS_MINUS_HALF) - 1.0;
    let exponent = abs - 0.5;
    let log_series = log(series(abs));
    let initial = exponent * log_base + log_series - LANCZOS;
    if x < 0.0 {
        let reflected = std::f64::consts::PI / (abs * sinpi(abs));
        return log(reflected.abs()) - initial;
    }
    initial
}
