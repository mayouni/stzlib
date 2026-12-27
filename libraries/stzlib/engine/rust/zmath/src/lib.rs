//! stz_zmath: the engine's transcendental functions as the Zig library runs them, so that an answer that goes through
//! one is the Zig's to the last bit (ZMATH-SHARED-01: moved here from stats part (e), and used by stats, by gpu core's
//! calibration and by neural's OCR). Ported from Zig 0.15.2, line for line, with their tables:
//!
//! * `exp`, `log`, `log2`, `sin`, `cos`, `tan`: compiler_rt (lib/compiler_rt/exp.zig, log.zig, log2.zig, sin.zig,
//!   cos.zig, tan.zig, with trig.zig's kernels and rem_pio2.zig / rem_pio2_large.zig's argument reduction; all ports of
//!   musl). The Zig's `@exp`, `@log`, `@log2`, `@sin`, `@cos` and `@tan` on an f64 lower to these: the shipped
//!   stz_stats.dll imports no mathematical function from the C runtime (its import table names only the heap, the
//!   start-up, stdio and two string functions of the UCRT), its PDB names compiler_rt's exp.zig, log.zig, log2.zig,
//!   sin.zig, cos.zig, tan.zig, trig.zig and rem_pio2*.zig, and a Zig program built with -lc and without it answers the
//!   same bits for every input of the tests below;
//! * `expm1`, `tanh`, `atan`, `atan2`, `asin`, `acos`, `pow`, `frexp`, `ldexp`: Zig's std.math (lib/std/math/expm1.zig,
//!   tanh.zig, atan.zig, atan2.zig, asin.zig, acos.zig, pow.zig, frexp.zig, ldexp.zig), Zig code compiled into the
//!   library. asin and acos were added 2026-12-17 for geo, with 400 vectors of their own;
//! * `log10`: compiler_rt (log10.zig), added 2026-12-17 with 400 vectors, for the crates moved onto this one that day.
//!
//! Rust's `f64::exp`, `ln`, `sin`... call the C runtime, whose answers differ from these in the last bit for a share of
//! inputs (the counts are in the tests: see `parity_with_the_zig`), and the stats group's fits amplify a last-bit
//! difference into a different picture. Every stats line whose Zig calls one of these functions calls it here.
//!
//! Two of the stats group's constants are folded by the Zig compiler rather than computed at run time: `@exp(-1.0)`
//! (umap.zig) and `@log(2.0)` (tree.zig). Zig computes a comptime_float in 128 bits through compiler_rt's `expq` and
//! `logq`, which call the 64-bit `exp` and `log`; the reference program prints them, and they are the run-time
//! `exp(-1.0)` and `log(2.0)` to the bit. So are rem_pio2.zig's multiples `k * pio2_1` and `k * pio2_1t`, which the
//! Zig computes at compile time in 128 bits and which are the 64-bit products for k = 1 to 4.
//!
//! The test vectors (`zmath/vectors.rs`) are the answers of Zig 0.15.2's own functions over 4,116 inputs, printed by a
//! reference program built with the Zig compiler (the program calls Zig's `@exp`... and `std.math...` directly; it
//! loads no stats library).
//!
//! stzlib-rust batch 5, 2026-12-03.
//!
//! `@sqrt`, `@floor`, `@ceil`, `@trunc`, `@round`, `@abs`, `@mulAdd` and the comparisons are exact in both languages
//! and stay Rust's own. Differences from the Zig: none in the answers. The floating-point exceptions compiler_rt raises
//! on purpose (`mem.doNotOptimizeAway(x + 0x1p120)` and the like) are not raised: nothing in the group reads the
//! exception flags. An `@intFromFloat` inside these functions only ever sees a value its own range check bounds, so the
//! conversions below cannot fail; they answer 0 if they ever did, where the Zig would stop the host.

#![allow(clippy::excessive_precision, clippy::unreadable_literal)]

pub mod float32;

/// The high 32 bits of a double.
fn hi32(bits: u64) -> u32 {
    u32::try_from(bits >> 32).unwrap_or(0)
}

/// The low 32 bits of a double.
fn lo32(bits: u64) -> u32 {
    u32::try_from(bits & 0xFFFF_FFFF).unwrap_or(0)
}

/// Zig's `@intFromFloat` into an i32 of a value the caller has bounded: cut toward zero.
fn trunc_i32(v: f64) -> i32 {
    stz_seam::exact_i64(v.trunc()).and_then(|i| i32::try_from(i).ok()).unwrap_or(0)
}

// ---- std.math: frexp.zig, ldexp.zig -----------------------------------------------------------------------------------

/// std.math.frexp for f64: a significand in [0.5, 1) and an exponent (subnormals normalised by their leading zeros);
/// zeros answer themselves and 0, an infinity or NaN itself (and 0).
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
            // @clz on the 52-bit mantissa
            let offset = m.leading_zeros() - 12;
            let shift = offset + 1;
            let mm = (m << shift) & ((1u64 << 52) - 1);
            let bits = sign | (1022u64 << 52) | mm;
            (f64::from_bits(bits), -1022 - i32::try_from(offset).unwrap_or(0))
        }
        0x7ff => (x, 0),
        _ => {
            let bits = (v & !(0x7ffu64 << 52)) | (1022u64 << 52);
            (f64::from_bits(bits), i32::try_from(e).unwrap_or(0) - 1022)
        }
    }
}

/// std.math.ldexp (= std.math.scalbn) for f64: x * 2^n, a subnormal result rounded as ldexp.zig rounds it.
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
            // overflow: an infinity of x's sign
            return f64::from_bits(f64::INFINITY.to_bits() | sign_bit);
        } else if exponent + n <= 0 {
            // the result is subnormal
            return f64::from_bits((repr << u32::try_from(n).unwrap_or(0)) | sign_bit);
        } else if exponent <= 0 {
            // the result is normal, but needs shifting
            let mut result = u64::try_from(n + exponent).unwrap_or(0) << MANTISSA_BITS;
            result |= (repr << u32::try_from(1 - exponent).unwrap_or(0)) & MANTISSA_MASK;
            return f64::from_bits(result | sign_bit);
        }
        // no shifting needed
        return f64::from_bits(repr + (u64::try_from(n).unwrap_or(0) << MANTISSA_BITS));
    }
    if n <= -exponent {
        if n < -(52 + exponent) {
            // severe underflow: a zero of x's sign
            return f64::from_bits(sign_bit);
        }
        // underflow: shift and round, ties to even
        let shift = u32::try_from((-n).min(-(exponent + n) + 1)).unwrap_or(1);
        let exact_tie = repr.trailing_zeros() == shift - 1;
        let mut result = repr & MANTISSA_MASK;
        result |= u64::from(exponent > 0) << MANTISSA_BITS;
        result >>= shift - 1;
        result = ((result + 1) >> 1) & !u64::from(exact_tie);
        return f64::from_bits(result | sign_bit);
    }
    // exact, no shifting needed
    f64::from_bits(repr - (u64::try_from(-n).unwrap_or(0) << MANTISSA_BITS))
}

// ---- compiler_rt: exp.zig, log.zig, log2.zig ----------------------------------------------------------------------------

/// compiler_rt's `exp` (exp.zig): Zig's `@exp` on an f64.
pub fn exp(x_: f64) -> f64 {
    const HALF: [f64; 2] = [0.5, -0.5];
    const LN2HI: f64 = 6.93147180369123816490e-01;
    const LN2LO: f64 = 1.90821492927058770002e-10;
    const INVLN2: f64 = 1.44269504088896338700e+00;
    const P1: f64 = 1.66666666666666019037e-01;
    const P2: f64 = -2.77777777770155933842e-03;
    const P3: f64 = 6.61375632143793436117e-05;
    const P4: f64 = -1.65339022054652515390e-06;
    const P5: f64 = 4.13813679705723846039e-08;

    let mut x = x_;
    let ux = x.to_bits();
    let mut hx = ux >> 32;
    let sign = usize::from(hx >> 31 != 0);
    hx &= 0x7FFF_FFFF;

    if x.is_nan() {
        return x;
    }
    // |x| >= 708.39 or nan
    if hx >= 0x4086_232B {
        if hx > 0x7FF0_0000 {
            return x;
        }
        if x > 709.782712893383973096 {
            return f64::INFINITY;
        }
        if x < -708.39641853226410622 && x < -745.13321910194110842 {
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
            // |x| >= 1.5 * ln2
            k = trunc_i32(INVLN2 * x + HALF[sign]);
        } else {
            let s = i32::from(sign != 0);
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

/// The coefficients log.zig and log2.zig share.
const LG1: f64 = 6.666666666666735130e-01;
const LG2: f64 = 3.999999999940941908e-01;
const LG3: f64 = 2.857142874366239149e-01;
const LG4: f64 = 2.222219843214978396e-01;
const LG5: f64 = 1.818357216161805012e-01;
const LG6: f64 = 1.531383769920937332e-01;
const LG7: f64 = 1.479819860511658591e-01;

/// log.zig and log2.zig's reduction of x into [sqrt(2)/2, sqrt(2)] with its exponent k; Err answers the special cases
/// (a zero, a negative number, an infinity, NaN, 1).
///
/// A subnormal x is scaled by 2^54 and its new high word taken, but the low word put back is the UNSCALED x's: the Zig
/// keeps `ix` from before the scaling (musl reads it again through its union). That is the Zig's answer, kept.
fn log_reduce(x_: f64) -> Result<(f64, i32), f64> {
    let mut x = x_;
    let ix = x.to_bits();
    let mut hx = hi32(ix);
    let mut k: i32 = 0;
    if hx < 0x0010_0000 || hx >> 31 != 0 {
        // log(+-0) = -inf
        if ix << 1 == 0 {
            return Err(f64::NEG_INFINITY);
        }
        // log(-#) = nan
        if hx >> 31 != 0 {
            return Err(f64::NAN);
        }
        // subnormal, scale x
        k -= 54;
        x *= 18014398509481984.0; // 0x1p54
        hx = hi32(x.to_bits());
    } else if hx >= 0x7FF0_0000 {
        return Err(x);
    } else if hx == 0x3FF0_0000 && ix << 32 == 0 {
        return Err(0.0);
    }
    // x into [sqrt(2) / 2, sqrt(2)]
    hx += 0x3FF0_0000 - 0x3FE6_A09E;
    k += i32::try_from(hx >> 20).unwrap_or(0) - 0x3FF;
    hx = (hx & 0x000F_FFFF) + 0x3FE6_A09E;
    let ix = (u64::from(hx) << 32) | (ix & 0xFFFF_FFFF);
    Ok((f64::from_bits(ix), k))
}

/// compiler_rt's `log` (log.zig): Zig's `@log` on an f64.
pub fn log(x_: f64) -> f64 {
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    let (x, k) = match log_reduce(x_) {
        Ok(v) => v,
        Err(special) => return special,
    };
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

/// compiler_rt's `log10` (log10.zig): Zig's `@log10` on an f64, which std.math.log10 is.
pub fn log10(x_: f64) -> f64 {
    const IVLN10HI: f64 = 4.34294481878168880939e-01;
    const IVLN10LO: f64 = 2.50829467116452752298e-11;
    const LOG10_2HI: f64 = 3.01029995663611771306e-01;
    const LOG10_2LO: f64 = 3.69423907715893078616e-13;
    let (x, k) = match log_reduce(x_) {
        Ok(v) => v,
        Err(special) => return special,
    };
    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    let hi = f64::from_bits((f - hfsq).to_bits() & (u64::MAX << 32));
    let lo = f - hi - hfsq + s * (hfsq + r);
    let mut val_hi = hi * IVLN10HI;
    let dk = f64::from(k);
    let y = dk * LOG10_2HI;
    let mut val_lo = dk * LOG10_2LO + (lo + hi) * IVLN10LO + lo * IVLN10HI;
    let ww = y + val_hi;
    val_lo += (y - ww) + val_hi;
    val_hi = ww;
    val_lo + val_hi
}

/// compiler_rt's `log2` (log2.zig): Zig's `@log2` on an f64, and std.math.log2 of a float.
pub fn log2(x_: f64) -> f64 {
    const IVLN2HI: f64 = 1.44269504072144627571e+00;
    const IVLN2LO: f64 = 1.67517131648865118353e-10;
    let (x, k) = match log_reduce(x_) {
        Ok(v) => v,
        Err(special) => return special,
    };
    let f = x - 1.0;
    let hfsq = 0.5 * f * f;
    let s = f / (2.0 + f);
    let z = s * s;
    let w = z * z;
    let t1 = w * (LG2 + w * (LG4 + w * LG6));
    let t2 = z * (LG1 + w * (LG3 + w * (LG5 + w * LG7)));
    let r = t2 + t1;
    // hi + lo = f - hfsq + s * (hfsq + R) ~ log(1 + f)
    let hi = f64::from_bits((f - hfsq).to_bits() & 0xFFFF_FFFF_0000_0000);
    let lo = f - hi - hfsq + s * (hfsq + r);
    let mut val_hi = hi * IVLN2HI;
    let mut val_lo = (lo + hi) * IVLN2LO + lo * IVLN2HI;
    // spadd(val_hi, val_lo, y)
    let y = f64::from(k);
    let ww = y + val_hi;
    val_lo += (y - ww) + val_hi;
    val_hi = ww;
    val_lo + val_hi
}

// ---- compiler_rt: trig.zig's kernels on [-pi/4, pi/4] --------------------------------------------------------------

/// trig.zig `__cos`: cos(x + y) for |x| <= pi/4, y the tail of x.
fn k_cos(x: f64, y: f64) -> f64 {
    const C1: f64 = 4.16666666666666019037e-02;
    const C2: f64 = -1.38888888888741095749e-03;
    const C3: f64 = 2.48015872894767294178e-05;
    const C4: f64 = -2.75573143513906633035e-07;
    const C5: f64 = 2.08757232129817482790e-09;
    const C6: f64 = -1.13596475577881948265e-11;
    let z = x * x;
    let zs = z * z;
    let r = z * (C1 + z * (C2 + z * C3)) + zs * zs * (C4 + z * (C5 + z * C6));
    let hz = 0.5 * z;
    let w = 1.0 - hz;
    w + (((1.0 - w) - hz) + (z * r - x * y))
}

/// trig.zig `__sin`: sin(x + y) for |x| <= pi/4; iy 0 says y is 0.
fn k_sin(x: f64, y: f64, iy: i32) -> f64 {
    const S1: f64 = -1.66666666666666324348e-01;
    const S2: f64 = 8.33333333332248946124e-03;
    const S3: f64 = -1.98412698298579493134e-04;
    const S4: f64 = 2.75573137070700676789e-06;
    const S5: f64 = -2.50507602534068634195e-08;
    const S6: f64 = 1.58969099521155010221e-10;
    let z = x * x;
    let w = z * z;
    let r = S2 + z * (S3 + z * S4) + z * w * (S5 + z * S6);
    let v = z * x;
    if iy == 0 { x + v * (S1 + z * r) } else { x - ((z * (0.5 * y - v * r) - y) - v * S1) }
}

/// trig.zig `__tan`: tan(x + y) for |x| <= pi/4, or -1/tan(x + y) when `odd`.
fn k_tan(x_: f64, y_: f64, odd: bool) -> f64 {
    const T: [f64; 13] = [
        3.33333333333334091986e-01,
        1.33333333333201242699e-01,
        5.39682539762260521377e-02,
        2.18694882948595424599e-02,
        8.86323982359930005737e-03,
        3.59207910759131235356e-03,
        1.45620945432529025516e-03,
        5.88041240820264096874e-04,
        2.46463134818469906812e-04,
        7.81794442939557092300e-05,
        7.14072491382608190305e-05,
        -1.85586374855275456654e-05,
        2.59073051863633712884e-05,
    ];
    const PIO4: f64 = 7.85398163397448278999e-01;
    const PIO4LO: f64 = 3.06161699786838301793e-17;

    let mut x = x_;
    let mut y = y_;
    let hx = hi32(x.to_bits());
    let big = (hx & 0x7fff_ffff) >= 0x3FE5_9428; // |x| >= 0.6744
    let mut sign = false;
    if big {
        sign = hx >> 31 != 0;
        if sign {
            x = -x;
            y = -y;
        }
        x = (PIO4 - x) + (PIO4LO - y);
        y = 0.0;
    }
    let z = x * x;
    let w = z * z;
    let mut r = T[1] + w * (T[3] + w * (T[5] + w * (T[7] + w * (T[9] + w * T[11]))));
    let mut v = z * (T[2] + w * (T[4] + w * (T[6] + w * (T[8] + w * (T[10] + w * T[12])))));
    let mut s = z * x;
    r = y + z * (s * (r + v) + y) + s * T[0];
    let w = x + r;
    if big {
        s = if odd { -1.0 } else { 1.0 };
        v = s - 2.0 * (x + (r - w * w / (w + s)));
        return if sign { -v } else { v };
    }
    if !odd {
        return w;
    }
    // -1.0 / (x + r) here
    let w0 = f64::from_bits(w.to_bits() & 0xffff_ffff_0000_0000);
    v = r - (w0 - x); // w0 + v = r + x
    let a = -1.0 / w;
    let a0 = f64::from_bits(a.to_bits() & 0xffff_ffff_0000_0000);
    a0 + a * (1.0 + a0 * w0 + a0 * v)
}

// ---- compiler_rt: rem_pio2.zig, rem_pio2_large.zig -----------------------------------------------------------------

const TOINT: f64 = 6755399441055744.0; // 1.5 / floatEps(f64)
const PIO4: f64 = 7.85398163397448278999e-01; // 0x1.921fb54442d18p-1
const INVPIO2: f64 = 6.36619772367581382433e-01;
const PIO2_1: f64 = 1.57079632673412561417e+00;
const PIO2_1T: f64 = 6.07710050650619224932e-11;
const PIO2_2: f64 = 6.07710050630396597660e-11;
const PIO2_2T: f64 = 2.02226624879595063154e-21;
const PIO2_3: f64 = 2.02226624871116645580e-21;
const PIO2_3T: f64 = 8.47842766036889956997e-32;

/// rem_pio2.zig `medium`: x - n * pi/2 to 85, 118 or 151 bits, for |x| < 2^20 * pi/2.
fn rem_pio2_medium(ix: u32, x: f64, y: &mut [f64; 2]) -> i32 {
    let mut fnv = x * INVPIO2 + TOINT - TOINT;
    let mut n = trunc_i32(fnv);
    let mut r = x - fnv * PIO2_1;
    let mut w = fnv * PIO2_1T; // 1st round, good to 85 bits
    if r - w < -PIO4 {
        n -= 1;
        fnv -= 1.0;
        r = x - fnv * PIO2_1;
        w = fnv * PIO2_1T;
    } else if r - w > PIO4 {
        n += 1;
        fnv += 1.0;
        r = x - fnv * PIO2_1;
        w = fnv * PIO2_1T;
    }
    y[0] = r - w;
    let mut ey = i32::try_from((y[0].to_bits() >> 52) & 0x7ff).unwrap_or(0);
    let ex = i32::try_from(ix >> 20).unwrap_or(0);
    if ex - ey > 16 {
        // 2nd round, good to 118 bits
        let mut t = r;
        w = fnv * PIO2_2;
        r = t - w;
        w = fnv * PIO2_2T - ((t - r) - w);
        y[0] = r - w;
        ey = i32::try_from((y[0].to_bits() >> 52) & 0x7ff).unwrap_or(0);
        if ex - ey > 49 {
            // 3rd round, good to 151 bits, covers all cases
            t = r;
            w = fnv * PIO2_3;
            r = t - w;
            w = fnv * PIO2_3T - ((t - r) - w);
            y[0] = r - w;
        }
    }
    y[1] = (r - y[0]) - w;
    n
}

/// rem_pio2.zig's one-round reduction by k * pi/2 (k = 1 to 4), for |x| <= 9pi/4 away from a multiple's neighbourhood.
/// `k * PIO2_1` and `k * PIO2_1T` are the Zig's compile-time products, which are these doubles (see the header).
fn rem_pio2_near(x: f64, k: f64, negative: bool, y: &mut [f64; 2]) {
    if !negative {
        let z = x - k * PIO2_1;
        y[0] = z - k * PIO2_1T;
        y[1] = (z - y[0]) - k * PIO2_1T;
    } else {
        let z = x + k * PIO2_1;
        y[0] = z + k * PIO2_1T;
        y[1] = (z - y[0]) + k * PIO2_1T;
    }
}

/// rem_pio2.zig `rem_pio2`: x - n * pi/2 as y[0] + y[1], answering n (only n & 3 is read).
fn rem_pio2(x: f64, y: &mut [f64; 2]) -> i32 {
    let ui = x.to_bits();
    let sign = ui >> 63 != 0;
    let ix = hi32(ui) & 0x7fff_ffff;
    if ix <= 0x400f_6a7a {
        // |x| ~<= 5pi/4
        if (ix & 0xfffff) == 0x921fb {
            // |x| ~= pi/2 or 2pi/2
            return rem_pio2_medium(ix, x, y);
        }
        if ix <= 0x4002_d97c {
            // |x| ~<= 3pi/4
            rem_pio2_near(x, 1.0, sign, y);
            return if sign { -1 } else { 1 };
        }
        rem_pio2_near(x, 2.0, sign, y);
        return if sign { -2 } else { 2 };
    }
    if ix <= 0x401c_463b {
        // |x| ~<= 9pi/4
        if ix <= 0x4015_fdbc {
            // |x| ~<= 7pi/4
            if ix == 0x4012_d97c {
                // |x| ~= 3pi/2
                return rem_pio2_medium(ix, x, y);
            }
            rem_pio2_near(x, 3.0, sign, y);
            return if sign { -3 } else { 3 };
        }
        if ix == 0x4019_21fb {
            // |x| ~= 4pi/2
            return rem_pio2_medium(ix, x, y);
        }
        rem_pio2_near(x, 4.0, sign, y);
        return if sign { -4 } else { 4 };
    }
    if ix < 0x4139_21fb {
        // |x| ~< 2^20 * (pi/2), medium size
        return rem_pio2_medium(ix, x, y);
    }
    if ix >= 0x7ff0_0000 {
        // x is inf or NaN
        y[0] = x - x;
        y[1] = y[0];
        return 0;
    }
    // set z = scalbn(|x|, -ilogb(x) + 23)
    let mut u = x.to_bits();
    u &= u64::MAX >> 12;
    u |= (0x3ffu64 + 23) << 52;
    let mut z = f64::from_bits(u);
    let mut tx = [0.0f64; 3];
    let mut i: usize = 0;
    while i < 2 {
        tx[i] = f64::from(trunc_i32(z));
        z = (z - tx[i]) * 16777216.0; // 0x1p24
        i += 1;
    }
    tx[i] = z;
    // skip zero terms, first term is non-zero
    while tx[i] == 0.0 {
        i -= 1;
    }
    let mut ty = [0.0f64; 2];
    let e0 = i32::try_from(ix >> 20).unwrap_or(0) - (0x3ff + 23);
    let n = rem_pio2_large(&tx, &mut ty, e0, i32::try_from(i + 1).unwrap_or(1));
    if sign {
        y[0] = -ty[0];
        y[1] = -ty[1];
        return -n;
    }
    y[0] = ty[0];
    y[1] = ty[1];
    n
}

/// rem_pio2_large.zig's table of 2/pi in 24-bit pieces.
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

/// rem_pio2_large.zig's pi/2 in 24-bit pieces.
const PIO2_PIECES: [f64; 8] = [
    1.57079625129699707031e+00,
    7.54978941586159635335e-08,
    5.39030252995776476554e-15,
    3.28200341580791294123e-22,
    1.27065575308067607349e-29,
    1.22933308981111328932e-36,
    2.73370053816464559624e-44,
    2.16741683877804819444e-51,
];

/// An index the reduction computes, never negative where the Zig reads it (`@intCast` to usize).
fn ix(v: i32) -> usize {
    usize::try_from(v).unwrap_or(0)
}

/// rem_pio2_large.zig `rem_pio2_large` at prec 1 (53 bits, two doubles out), the precision rem_pio2.zig asks: the
/// reduction of a large x (|x| >= 2^20 * pi/2) by the 1,584 bits of 2/pi it needs. Answers n & 7.
fn rem_pio2_large(x: &[f64], y: &mut [f64; 2], e0: i32, nx: i32) -> i32 {
    const JK: i32 = 4; // init_jk[1]
    const JP: i32 = JK;
    let mut iq = [0i32; 20];
    let mut f = [0.0f64; 20];
    let mut fq = [0.0f64; 20];
    let mut q = [0.0f64; 20];

    // determine jx, jv, q0, note that 3 > q0
    let jx = nx - 1;
    let mut jv = (e0 - 3).div_euclid(24); // @divFloor
    if jv < 0 {
        jv = 0;
    }
    let mut q0 = e0 - 24 * (jv + 1);

    // set up f[0] to f[jx + jk] where f[jx + jk] = ipio2[jv + jk]
    let mut j = jv - jx;
    let m = jx + JK;
    let mut i = 0;
    while i <= m {
        f[ix(i)] = if j < 0 { 0.0 } else { f64::from(IPIO2[ix(j)]) };
        i += 1;
        j += 1;
    }
    // compute q[0], q[1], ... q[jk]
    i = 0;
    while i <= JK {
        j = 0;
        let mut fw = 0.0f64;
        while j <= jx {
            fw += x[ix(j)] * f[ix(jx + i - j)];
            j += 1;
        }
        q[ix(i)] = fw;
        i += 1;
    }
    let mut jz = JK;

    loop {
        // recompute: distill q[] into iq[] reversingly
        i = 0;
        j = jz;
        let mut z = q[ix(jz)];
        while j > 0 {
            let fw = f64::from(trunc_i32(5.9604644775390625e-8 * z)); // 0x1p-24
            iq[ix(i)] = trunc_i32(z - 16777216.0 * fw); // 0x1p24
            z = q[ix(j - 1)] + fw;
            i += 1;
            j -= 1;
        }

        // compute n
        z = ldexp(z, q0); // actual value of z
        z -= 8.0 * (z * 0.125).floor(); // trim off integer >= 8
        let mut n = trunc_i32(z);
        z -= f64::from(n);
        let mut ih = 0;
        if q0 > 0 {
            // need iq[jz-1] to determine n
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
            // q > 0.5
            n += 1;
            let mut carry = 0;
            i = 0;
            while i < jz {
                // compute 1-q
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
                // rare case: chance is 1 in 12 (q0 is 1 or 2 here, the Zig's `else => unreachable`)
                if q0 == 1 {
                    iq[ix(jz - 1)] &= 0x7f_ffff;
                } else {
                    iq[ix(jz - 1)] &= 0x3f_ffff;
                }
            }
            if ih == 2 {
                z = 1.0 - z;
                if carry != 0 {
                    z -= ldexp(1.0, q0);
                }
            }
        }

        // check if recomputation is needed
        if z == 0.0 {
            j = 0;
            i = jz - 1;
            while i >= JK {
                j |= iq[ix(i)];
                i -= 1;
            }
            if j == 0 {
                // need recomputation
                let mut k = 1;
                while iq[ix(JK - k)] == 0 {
                    k += 1; // k = no. of terms needed
                }
                i = jz + 1;
                while i <= jz + k {
                    // add q[jz+1] to q[jz+k]
                    f[ix(jx + i)] = f64::from(IPIO2[ix(jv + i)]);
                    j = 0;
                    let mut fw = 0.0f64;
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

        // chop off zero terms
        if z == 0.0 {
            jz -= 1;
            q0 -= 24;
            while iq[ix(jz)] == 0 {
                jz -= 1;
                q0 -= 24;
            }
        } else {
            // break z into 24-bit if necessary
            z = ldexp(z, -q0);
            if z >= 16777216.0 {
                let fw = f64::from(trunc_i32(5.9604644775390625e-8 * z));
                iq[ix(jz)] = trunc_i32(z - 16777216.0 * fw);
                jz += 1;
                q0 += 24;
                iq[ix(jz)] = trunc_i32(fw);
            } else {
                iq[ix(jz)] = trunc_i32(z);
            }
        }

        // convert integer "bit" chunk to floating-point value
        let mut fw = ldexp(1.0, q0);
        i = jz;
        while i >= 0 {
            q[ix(i)] = fw * f64::from(iq[ix(i)]);
            fw *= 5.9604644775390625e-8;
            i -= 1;
        }

        // compute PIo2[0, ..., jp] * q[jz, ..., 0]
        i = jz;
        while i >= 0 {
            let mut fw = 0.0f64;
            let mut k = 0;
            while k <= JP && k <= jz - i {
                fw += PIO2_PIECES[ix(k)] * q[ix(i + k)];
                k += 1;
            }
            fq[ix(jz - i)] = fw;
            i -= 1;
        }

        // compress fq[] into y[] (prec 1)
        let mut fw = 0.0f64;
        i = jz;
        while i >= 0 {
            fw += fq[ix(i)];
            i -= 1;
        }
        y[0] = if ih == 0 { fw } else { -fw };
        fw = fq[0] - fw;
        i = 1;
        while i <= jz {
            fw += fq[ix(i)];
            i += 1;
        }
        y[1] = if ih == 0 { fw } else { -fw };
        return n & 7;
    }
}

// ---- compiler_rt: sin.zig, cos.zig, tan.zig ------------------------------------------------------------------------

/// compiler_rt's `sin` (sin.zig): Zig's `@sin` on an f64.
pub fn sin(x: f64) -> f64 {
    let ix = hi32(x.to_bits()) & 0x7fff_ffff;
    // |x| ~< pi/4
    if ix <= 0x3fe9_21fb {
        if ix < 0x3e50_0000 {
            // |x| < 2^-26
            return x;
        }
        return k_sin(x, 0.0, 0);
    }
    // sin(Inf or NaN) is NaN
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

/// compiler_rt's `cos` (cos.zig): Zig's `@cos` on an f64.
pub fn cos(x: f64) -> f64 {
    let ix = hi32(x.to_bits()) & 0x7fff_ffff;
    // |x| ~< pi/4
    if ix <= 0x3fe9_21fb {
        if ix < 0x3e46_a09e {
            // |x| < 2^-27 * sqrt(2)
            return 1.0;
        }
        return k_cos(x, 0.0);
    }
    // cos(Inf or NaN) is NaN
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

/// compiler_rt's `tan` (tan.zig): Zig's `@tan` on an f64.
pub fn tan(x: f64) -> f64 {
    let ix = hi32(x.to_bits()) & 0x7fff_ffff;
    // |x| ~< pi/4
    if ix <= 0x3fe9_21fb {
        if ix < 0x3e40_0000 {
            // |x| < 2^-27
            return x;
        }
        return k_tan(x, 0.0, false);
    }
    // tan(Inf or NaN) is NaN
    if ix >= 0x7ff0_0000 {
        return x - x;
    }
    let mut y = [0.0f64; 2];
    let n = rem_pio2(x, &mut y);
    k_tan(y[0], y[1], n & 1 != 0)
}

// ---- std.math: expm1.zig, tanh.zig ---------------------------------------------------------------------------------

/// std.math.expm1 for f64 (expm1.zig's `expm1_64`): e^x - 1, exact near 0.
pub fn expm1(x_: f64) -> f64 {
    const O_THRESHOLD: f64 = 7.09782712893383973096e+02;
    const LN2_HI: f64 = 6.93147180369123816490e-01;
    const LN2_LO: f64 = 1.90821492927058770002e-10;
    const INVLN2: f64 = 1.44269504088896338700e+00;
    const Q1: f64 = -3.33333333333331316428e-02;
    const Q2: f64 = 1.58730158725481460165e-03;
    const Q3: f64 = -7.93650757867487942473e-05;
    const Q4: f64 = 4.00821782732936239552e-06;
    const Q5: f64 = -2.01099218183624371326e-07;

    if x_.is_nan() {
        return f64::NAN;
    }
    let mut x = x_;
    let ux = x.to_bits();
    let hx = hi32(ux) & 0x7FFF_FFFF;
    let sign = ux >> 63;

    if x == f64::NEG_INFINITY {
        return -1.0;
    }
    // filter out huge argument
    if hx >= 0x4043_687A {
        // |x| >= 56 * ln2
        if hx > 0x7FF0_0000 {
            return x;
        }
        if sign != 0 {
            return -1.0;
        }
        if x > O_THRESHOLD {
            return f64::INFINITY;
        }
    }

    let mut c = 0.0f64; // read only when k != 0, where it is set
    let k: i32;
    // argument reduction
    if hx > 0x3FD6_2E42 {
        // |x| > 0.5 * ln2
        let hi: f64;
        let lo: f64;
        if hx < 0x3FF0_A2B2 {
            // |x| < 1.5 * ln2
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
            k = trunc_i32(kf);
            let t = f64::from(k);
            hi = x - t * LN2_HI;
            lo = t * LN2_LO;
        }
        x = hi - lo;
        c = (hi - x) - lo;
    } else if hx < 0x3C90_0000 {
        // |x| < 2^-54, return x
        return x;
    } else {
        k = 0;
    }

    let hfx = 0.5 * x;
    let hxs = x * hfx;
    let r1 = 1.0 + hxs * (Q1 + hxs * (Q2 + hxs * (Q3 + hxs * (Q4 + hxs * Q5))));
    let t = 3.0 - r1 * hfx;
    let mut e = hxs * ((r1 - t) / (6.0 - x * t));

    // c is 0
    if k == 0 {
        return x - (x * e - hxs);
    }
    e = x * (e - c) - c;
    e -= hxs;

    // exp(x) ~ 2^k (x_reduced - e + 1)
    if k == -1 {
        return 0.5 * (x - e) - 0.5;
    }
    if k == 1 {
        if x < -0.25 {
            return -2.0 * (e - (x + 0.5));
        }
        return 1.0 + 2.0 * (x - e);
    }

    let twopk = f64::from_bits(u64::try_from(0x3FF + k).unwrap_or(0) << 52);
    if !(0..=56).contains(&k) {
        let mut y = x - e + 1.0;
        if k == 1024 {
            y = y * 2.0 * f64::from_bits(0x7FE0_0000_0000_0000); // 0x1.0p1023
        } else {
            y *= twopk;
        }
        return y - 1.0;
    }
    let uf = f64::from_bits(u64::try_from(0x3FF - k).unwrap_or(0) << 52);
    if k < 20 { (x - e + (1.0 - uf)) * twopk } else { (x - (e + uf) + 1.0) * twopk }
}

/// std.math.tanh for f64 (tanh.zig's `tanh64`), through expm1.
pub fn tanh(x: f64) -> f64 {
    let u = x.to_bits();
    let ux = u & 0x7FFF_FFFF_FFFF_FFFF;
    let w = hi32(ux);
    let ax = f64::from_bits(ux);
    let sign = (u >> 63) != 0;

    let t: f64;
    if w > 0x3FE1_93EA {
        // |x| > log(3) / 2 ~= 0.5493 or nan
        if w > 0x4034_0000 {
            // |x| > 20 or nan
            t = 1.0 - 0.0 / ax;
        } else {
            let e = expm1(2.0 * ax);
            t = 1.0 - 2.0 / (e + 2.0);
        }
    } else if w > 0x3FD0_58AE {
        // |x| > log(5 / 3) / 2 ~= 0.2554
        let e = expm1(2.0 * ax);
        t = e / (e + 2.0);
    } else if w >= 0x0010_0000 {
        // |x| >= 0x1.0p-1022
        let e = expm1(-2.0 * ax);
        t = -e / (e + 2.0);
    } else {
        // |x| is subnormal
        t = ax;
    }
    if sign { -t } else { t }
}

// ---- std.math: atan.zig, atan2.zig ---------------------------------------------------------------------------------

/// std.math.atan for f64 (atan.zig's `atan64`).
pub fn atan(x_: f64) -> f64 {
    const ATANHI: [f64; 4] = [
        4.63647609000806093515e-01, // atan(0.5)hi
        7.85398163397448278999e-01, // atan(1.0)hi
        9.82793723247329054082e-01, // atan(1.5)hi
        1.57079632679489655800e+00, // atan(inf)hi
    ];
    const ATANLO: [f64; 4] = [
        2.26987774529616870924e-17, // atan(0.5)lo
        3.06161699786838301793e-17, // atan(1.0)lo
        1.39033110312309984516e-17, // atan(1.5)lo
        6.12323399573676603587e-17, // atan(inf)lo
    ];
    const AT: [f64; 11] = [
        3.33333333333329318027e-01,
        -1.99999999998764832476e-01,
        1.42857142725034663711e-01,
        -1.11111104054623557880e-01,
        9.09088713343650656196e-02,
        -7.69187620504482999495e-02,
        6.66107313738753120669e-02,
        -5.83357013379057348645e-02,
        4.97687799461593236017e-02,
        -3.65315727442169155270e-02,
        1.62858201153657823623e-02,
    ];

    let mut x = x_;
    let mut ix = hi32(x.to_bits());
    let sign = ix >> 31;
    ix &= 0x7FFF_FFFF;

    // |x| >= 2^66
    if ix >= 0x4410_0000 {
        if x.is_nan() {
            return x;
        }
        let z = ATANHI[3] + f64::from_bits(0x3870_0000_0000_0000); // + 0x1.0p-120
        return if sign != 0 { -z } else { z };
    }

    let id: Option<usize>;
    if ix < 0x3FDC_0000 {
        // |x| < 0.4375
        if ix < 0x3E40_0000 {
            // |x| < 2^-27
            return x;
        }
        id = None;
    } else {
        x = x.abs();
        if ix < 0x3FF3_0000 {
            // |x| < 1.1875
            if ix < 0x3FE6_0000 {
                // 7/16 <= |x| < 11/16
                id = Some(0);
                x = (2.0 * x - 1.0) / (2.0 + x);
            } else {
                // 11/16 <= |x| < 19/16
                id = Some(1);
                x = (x - 1.0) / (x + 1.0);
            }
        } else if ix < 0x4003_8000 {
            // |x| < 2.4375
            id = Some(2);
            x = (x - 1.5) / (1.0 + 1.5 * x);
        } else {
            // 2.4375 <= |x| < 2^66
            id = Some(3);
            x = -1.0 / x;
        }
    }

    let z = x * x;
    let w = z * z;
    let s1 = z * (AT[0] + w * (AT[2] + w * (AT[4] + w * (AT[6] + w * (AT[8] + w * AT[10])))));
    let s2 = w * (AT[1] + w * (AT[3] + w * (AT[5] + w * (AT[7] + w * AT[9]))));
    match id {
        Some(i) => {
            let zz = ATANHI[i] - ((x * (s1 + s2) - ATANLO[i]) - x);
            if sign != 0 { -zz } else { zz }
        }
        None => x - x * (s1 + s2),
    }
}

/// std.math.atan2(y, x) for f64 (atan2.zig's `atan2_64`).
pub fn atan2(y: f64, x: f64) -> f64 {
    const PI: f64 = 3.1415926535897931160E+00;
    const PI_LO: f64 = 1.2246467991473531772E-16;

    if x.is_nan() || y.is_nan() {
        return x + y;
    }
    let ux = x.to_bits();
    let mut ix = hi32(ux);
    let lx = lo32(ux);
    let uy = y.to_bits();
    let mut iy = hi32(uy);
    let ly = lo32(uy);

    // x = 1.0
    if (ix.wrapping_sub(0x3FF0_0000) | lx) == 0 {
        return atan(y);
    }
    // 2 * sign(x) + sign(y)
    let m = ((iy >> 31) & 1) | ((ix >> 30) & 2);
    ix &= 0x7FFF_FFFF;
    iy &= 0x7FFF_FFFF;

    if (iy | ly) == 0 {
        return match m {
            0 | 1 => y,  // atan(+-0, +...)
            2 => PI,     // atan(+0, -...)
            _ => -PI,    // atan(-0, -...)
        };
    }
    if (ix | lx) == 0 {
        return if m & 1 != 0 { -PI / 2.0 } else { PI / 2.0 };
    }
    if ix == 0x7FF0_0000 {
        if iy == 0x7FF0_0000 {
            return match m {
                0 => PI / 4.0,        // atan(+inf, +inf)
                1 => -PI / 4.0,       // atan(-inf, +inf)
                2 => 3.0 * PI / 4.0,  // atan(+inf, -inf)
                _ => -3.0 * PI / 4.0, // atan(-inf, -inf)
            };
        }
        return match m {
            0 => 0.0,  // atan(+..., +inf)
            1 => -0.0, // atan(-..., +inf)
            2 => PI,   // atan(+..., -inf)
            _ => -PI,  // atan(-..., -inf)
        };
    }
    // |y / x| > 2^64
    if ix.wrapping_add(64 << 20) < iy || iy == 0x7FF0_0000 {
        return if m & 1 != 0 { -PI / 2.0 } else { PI / 2.0 };
    }
    // z = atan(|y / x|) without spurious underflow
    let z = if (m & 2) != 0 && iy.wrapping_add(64 << 20) < ix { 0.0 } else { atan((y / x).abs()) };
    match m {
        0 => z,                  // atan(+, +)
        1 => -z,                 // atan(-, +)
        2 => PI - (z - PI_LO),   // atan(+, -)
        _ => (z - PI_LO) - PI,   // atan(-, -)
    }
}

// ---- std.math: pow.zig ----------------------------------------------------------------------------------------------

/// pow.zig's `isOddInteger`.
fn is_odd_integer(x: f64) -> bool {
    if x.abs() >= 9007199254740992.0 {
        // 1 << 53: every double past it is an even integer
        return false;
    }
    let ipart = x.trunc();
    x - ipart == 0.0 && stz_seam::exact_i64(ipart).is_some_and(|i| i & 1 == 1)
}

/// std.math.pow(f64, x, y) (pow.zig, the port of Go's): the special cases, then the integer part of y by repeated
/// squaring of x's significand and the fractional part through `exp` and `log`.
pub fn pow(x: f64, y: f64) -> f64 {
    // pow(x, +-0) = 1 for all x; pow(1, y) = 1 for all y
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    // pow(nan, y) = nan for all y; pow(x, nan) = nan for all x
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    // pow(x, 1) = x for all x
    if y == 1.0 {
        return x;
    }
    if x == 0.0 {
        if y < 0.0 {
            // pow(+-0, y) = +-inf for y an odd integer, +inf otherwise
            return if is_odd_integer(y) { f64::INFINITY.copysign(x) } else { f64::INFINITY };
        }
        return if is_odd_integer(y) { x } else { 0.0 };
    }
    if y.is_infinite() {
        // pow(-1, inf) = 1 for all x
        if x == -1.0 {
            return 1.0;
        }
        // pow(x, +inf) = +0 for |x| < 1; pow(x, -inf) = +0 for |x| > 1; +inf otherwise
        return if (x.abs() < 1.0) == (y == f64::INFINITY) { 0.0 } else { f64::INFINITY };
    }
    if x.is_infinite() {
        if x == f64::NEG_INFINITY {
            return pow(1.0 / x, -y);
        }
        // pow(+inf, y) = +0 for y < 0, +inf for y > 0
        if y < 0.0 {
            return 0.0;
        }
        if y > 0.0 {
            return f64::INFINITY;
        }
    }
    // special case sqrt
    if y == 0.5 {
        return x.sqrt();
    }
    if y == -0.5 {
        return 1.0 / x.sqrt();
    }

    // math.modf(@abs(y))
    let ay = y.abs();
    let mut yi = ay.trunc();
    let mut yf = ay - yi;
    if yf != 0.0 && x < 0.0 {
        return f64::NAN;
    }
    if yi >= 9223372036854775808.0 {
        // 1 << 63
        return exp(y * log(x));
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
        a1 = exp(yf * log(x));
    }

    // a *= x^yi
    let (mut x1, mut xe) = frexp(x);
    let mut i: i64 = stz_seam::exact_i64(yi).unwrap_or(0);
    const OVERFLOW_SHIFT: i32 = 11 + 1; // floatExponentBits(f64) + 1
    while i != 0 {
        if xe < -(1 << OVERFLOW_SHIFT) || (1 << OVERFLOW_SHIFT) < xe {
            // catch xe before it overflows the left shift below: the final ldexp under- or overflows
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

// ---- std.math: asin.zig, acos.zig (stzlib-rust, 2026-12-17, for geo) ------------------------------------------------

fn asin_r64(z: f64) -> f64 {
    const PS0: f64 = 1.66666666666666657415e-01;
    const PS1: f64 = -3.25565818622400915405e-01;
    const PS2: f64 = 2.01212532134862925881e-01;
    const PS3: f64 = -4.00555345006794114027e-02;
    const PS4: f64 = 7.91534994289814532176e-04;
    const PS5: f64 = 3.47933107596021167570e-05;
    const QS1: f64 = -2.40339491173441421878e+00;
    const QS2: f64 = 2.02094576023350569471e+00;
    const QS3: f64 = -6.88283971605453293030e-01;
    const QS4: f64 = 7.70381505559019352791e-02;
    let p = z * (PS0 + z * (PS1 + z * (PS2 + z * (PS3 + z * (PS4 + z * PS5)))));
    let q = 1.0 + z * (QS1 + z * (QS2 + z * (QS3 + z * QS4)));
    p / q
}

const PIO2_HI: f64 = 1.57079632679489655800e+00;
const PIO2_LO: f64 = 6.12323399573676603587e-17;
const TINY: f64 = f64::from_bits(0x3870_0000_0000_0000); // 0x1.0p-120

/// asin(x), as Zig's std.math computes it.
pub fn asin(x: f64) -> f64 {
    let hx = hi32(x.to_bits());
    let ix = hx & 0x7fff_ffff;
    if ix >= 0x3ff0_0000 {
        let lx = lo32(x.to_bits());
        if ((ix - 0x3ff0_0000) | lx) == 0 {
            return x * PIO2_HI + TINY;
        }
        return f64::NAN;
    }
    if ix < 0x3fe0_0000 {
        if ix < 0x3e50_0000 && ix >= 0x0010_0000 {
            return x;
        }
        return x + x * asin_r64(x * x);
    }
    let z = (1.0 - x.abs()) * 0.5;
    let s = z.sqrt();
    let r = asin_r64(z);
    let fx = if ix >= 0x3fef_3333 {
        PIO2_HI - 2.0 * (s + s * r)
    } else {
        let df = f64::from_bits(s.to_bits() & 0xffff_ffff_0000_0000);
        let c = (z - df * df) / (s + df);
        0.5 * PIO2_HI - (2.0 * s * r - (PIO2_LO - 2.0 * c) - (0.5 * PIO2_HI - 2.0 * df))
    };
    if hx >> 31 != 0 { -fx } else { fx }
}

/// acos(x), as Zig's std.math computes it.
pub fn acos(x: f64) -> f64 {
    let hx = hi32(x.to_bits());
    let ix = hx & 0x7fff_ffff;
    if ix >= 0x3ff0_0000 {
        let lx = lo32(x.to_bits());
        if ((ix - 0x3ff0_0000) | lx) == 0 {
            return if hx >> 31 != 0 { 2.0 * PIO2_HI + TINY } else { 0.0 };
        }
        return f64::NAN;
    }
    if ix < 0x3fe0_0000 {
        if ix <= 0x3c60_0000 {
            return PIO2_HI + TINY;
        }
        return PIO2_HI - (x - (PIO2_LO - x * asin_r64(x * x)));
    }
    if hx >> 31 != 0 {
        let z = (1.0 + x) * 0.5;
        let s = z.sqrt();
        let w = asin_r64(z) * s - PIO2_LO;
        return 2.0 * (PIO2_HI - (s + w));
    }
    let z = (1.0 - x) * 0.5;
    let s = z.sqrt();
    let df = f64::from_bits(s.to_bits() & 0xffff_ffff_0000_0000);
    let c = (z - df * df) / (s + df);
    let w = asin_r64(z) * s + c;
    2.0 * (df + w)
}

/// std.math.cbrt on an f64 (cbrt.zig's cbrt64, from musl), added 2026-12-17 for gpu's colour conversions.
pub fn cbrt(x: f64) -> f64 {
    const B1: u32 = 715_094_163;
    const B2: u32 = 696_219_795;
    const P0: f64 = 1.87595182427177009643;
    const P1: f64 = -1.88497979543377169875;
    const P2: f64 = 1.621429720105354466140;
    const P3: f64 = -0.758397934778766047437;
    const P4: f64 = 0.145996192886612446982;
    let mut u = x.to_bits();
    let mut hx = hi32(u) & 0x7FFF_FFFF;
    if hx >= 0x7FF0_0000 {
        return x + x;
    }
    if hx < 0x0010_0000 {
        u = (x * 18_014_398_509_481_984.0).to_bits(); // 0x1.0p54
        hx = hi32(u) & 0x7FFF_FFFF;
        if hx == 0 {
            return x;
        }
        hx = hx / 3 + B2;
    } else {
        hx = hx / 3 + B1;
    }
    u &= 1 << 63;
    u |= u64::from(hx) << 32;
    let mut t = f64::from_bits(u);
    let r = (t * t) * (t / x);
    t = t * ((P0 + r * (P1 + r * P2)) + ((r * r) * r) * (P3 + r * P4));
    u = t.to_bits();
    u = (u + 0x8000_0000) & 0xFFFF_FFFF_C000_0000;
    t = f64::from_bits(u);
    let s = t * t;
    let mut q = x / s;
    let w = t + t;
    q = (q - t) / (w + q);
    t + t * q
}

/// hypotFused of hypot.zig: the f64 form, with fused multiply-adds.
fn hypot_fused(x: f64, y: f64) -> f64 {
    let r = x.mul_add(x, y * y).sqrt();
    let rr = r * r;
    let xx = x * x;
    let z = (-y).mul_add(y, rr - xx) + r.mul_add(r, -rr) - x.mul_add(x, -xx);
    r - z / (2.0 * r)
}

/// std.math.hypot on two f64 (hypot.zig), added 2026-12-25 for image's corner fit: sqrt(x^2 + y^2) without needless
/// overflow or underflow. Rust's `f64::hypot` is the C runtime's, which may differ in the last bit.
///
/// ONE REPAIR (ZMATH-HYPOT-01, 2026-12-27): hypot.zig scales by floatEpsAt(incre), about 2^-79, too little for numbers
/// past about 1e176 or below about 1e-179, whose squares still overflow or vanish: it answers NaN for (3e300, 4e300)
/// and for (3e-200, 4e-200), and loses digits just before. The scale here is 2^-600, a power of two too. Over 60 million
/// pairs of every size, the answers are the Zig's bits wherever the Zig's were right.
pub fn hypot(x: f64, y: f64) -> f64 {
    let lower = f64::MIN_POSITIVE.sqrt();
    let upper = (f64::MAX / 2.0).sqrt();
    let incre = (f64::EPSILON / 2.0).sqrt();
    let scale = f64::from_bits((1023 - 600) << 52);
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

/// The functions as methods, named apart from the standard library's (an inherent method wins over a trait's of the
/// same name): `x.zsin()` where the Zig writes `@sin(x)`, `y.zatan2(x)` for `math.atan2(y, x)`.
pub trait ZigMath {
    fn zsin(self) -> f64;
    fn zcos(self) -> f64;
    fn ztan(self) -> f64;
    fn zln(self) -> f64;
    fn zexp(self) -> f64;
    fn zatan(self) -> f64;
    fn zatan2(self, x: f64) -> f64;
    fn zasin(self) -> f64;
    fn zacos(self) -> f64;
    fn zlog10(self) -> f64;
    fn zlog2(self) -> f64;
    fn zpow(self, y: f64) -> f64;
    fn ztanh(self) -> f64;
    fn zexpm1(self) -> f64;
    fn zcbrt(self) -> f64;
}

impl ZigMath for f64 {
    fn zsin(self) -> f64 {
        sin(self)
    }
    fn zcos(self) -> f64 {
        cos(self)
    }
    fn ztan(self) -> f64 {
        tan(self)
    }
    fn zln(self) -> f64 {
        log(self)
    }
    fn zexp(self) -> f64 {
        exp(self)
    }
    fn zatan(self) -> f64 {
        atan(self)
    }
    fn zatan2(self, x: f64) -> f64 {
        atan2(self, x)
    }
    fn zasin(self) -> f64 {
        asin(self)
    }
    fn zacos(self) -> f64 {
        acos(self)
    }
    fn zlog10(self) -> f64 {
        log10(self)
    }
    fn zlog2(self) -> f64 {
        log2(self)
    }
    fn zpow(self, y: f64) -> f64 {
        pow(self, y)
    }
    fn ztanh(self) -> f64 {
        tanh(self)
    }
    fn zexpm1(self) -> f64 {
        expm1(self)
    }
    fn zcbrt(self) -> f64 {
        cbrt(self)
    }
}

/// The f32 functions as methods: `v.zexp()` where the Zig writes `@exp(v)` on an f32 (compiler_rt's expf...).
pub trait ZigMath32 {
    fn zexp(self) -> f32;
    fn zsin(self) -> f32;
    fn zcos(self) -> f32;
    fn ztan(self) -> f32;
    fn zln(self) -> f32;
    fn zatan2(self, x: f32) -> f32;
    fn zasin(self) -> f32;
    fn zacos(self) -> f32;
    fn ztanh(self) -> f32;
    fn zpow(self, y: f32) -> f32;
}

impl ZigMath32 for f32 {
    fn zexp(self) -> f32 {
        float32::expf(self)
    }
    fn zsin(self) -> f32 {
        float32::sinf(self)
    }
    fn zcos(self) -> f32 {
        float32::cosf(self)
    }
    fn ztan(self) -> f32 {
        float32::tanf(self)
    }
    fn zln(self) -> f32 {
        float32::logf(self)
    }
    fn zatan2(self, x: f32) -> f32 {
        float32::atan2f(self, x)
    }
    fn zasin(self) -> f32 {
        float32::asinf(self)
    }
    fn zacos(self) -> f32 {
        float32::acosf(self)
    }
    fn ztanh(self) -> f32 {
        float32::tanhf(self)
    }
    fn zpow(self, y: f32) -> f32 {
        float32::powf(self, y)
    }
}

#[cfg(test)]
mod vectors;

#[cfg(test)]
mod tests {
    use super::vectors;
    use super::*;

    /// ZMATH-HYPOT-01: sizes whose squares leave f64's range, where hypot.zig answers NaN.
    #[test]
    fn hypot_at_the_ends_of_the_range() {
        for (k, want) in [(1e300, 5e300), (1e200, 5e200), (1e-200, 5e-200), (1e-300, 5e-300), (1e-320, 5e-320)] {
            let got = hypot(3.0 * k, -4.0 * k);
            assert!((got - want).abs() <= want * 1e-3 * f64::from(u8::from(want < 1e-307)) + want * 4e-16, "{got:e}");
        }
        assert_eq!(hypot(1.7e308, 1.7e308), f64::INFINITY);
    }

    /// Whether Rust's std answers other bits than the Zig, and whether it is only a NaN's sign or payload.
    fn tally(std_bits: u64, want: u64, differs: &mut usize, nan_only: &mut usize) {
        if std_bits != want {
            *differs += 1;
            if f64::from_bits(std_bits).is_nan() && f64::from_bits(want).is_nan() {
                *nan_only += 1;
            }
        }
    }

    /// A unary function's vectors: (input bits, the Zig's answer bits). Prints how many inputs Rust's std (when given)
    /// answers with other bits; panics on the first input where this port's bits are not the Zig's.
    fn check1(name: &str, f: fn(f64) -> f64, std_f: Option<fn(f64) -> f64>, v: &[(u64, u64)]) {
        let (mut differs, mut nan_only) = (0, 0);
        for &(xin, want) in v {
            let x = f64::from_bits(xin);
            let got = f(x).to_bits();
            assert_eq!(got, want, "{name}({x:e} = {xin:#018x}): {got:#018x}, the Zig answers {want:#018x}");
            if let Some(g) = std_f {
                tally(g(x).to_bits(), want, &mut differs, &mut nan_only);
            }
        }
        if std_f.is_some() {
            println!(
                "zmath parity: {name}: {} inputs, {} bit-equal; Rust std differs on {differs} ({nan_only} of them a NaN's bits only)",
                v.len(),
                v.len()
            );
        } else {
            println!("zmath parity: {name}: {} inputs, {} bit-equal (Rust's std has no {name})", v.len(), v.len());
        }
    }

    /// A binary function's vectors: (first input bits, second input bits, the Zig's answer bits).
    fn check2(name: &str, f: fn(f64, f64) -> f64, std_f: fn(f64, f64) -> f64, v: &[(u64, u64, u64)]) {
        let (mut differs, mut nan_only) = (0, 0);
        for &(ain, bin, want) in v {
            let (a, b) = (f64::from_bits(ain), f64::from_bits(bin));
            let got = f(a, b).to_bits();
            assert_eq!(got, want, "{name}({a:e}, {b:e}) = {got:#018x}, the Zig answers {want:#018x}");
            tally(std_f(a, b).to_bits(), want, &mut differs, &mut nan_only);
        }
        println!(
            "zmath parity: {name}: {} inputs, {} bit-equal; Rust std differs on {differs} ({nan_only} of them a NaN's bits only)",
            v.len(),
            v.len()
        );
    }

    #[test]
    fn parity_with_the_zig() {
        check1("exp", exp, Some(f64::exp), vectors::EXP);
        check1("log", log, Some(f64::ln), vectors::LOG);
        check1("log2", log2, Some(f64::log2), vectors::LOG2);
        check1("sin", sin, Some(f64::sin), vectors::SIN);
        check1("cos", cos, Some(f64::cos), vectors::COS);
        check1("tan", tan, Some(f64::tan), vectors::TAN);
        check1("expm1", expm1, Some(f64::exp_m1), vectors::EXPM1);
        check1("tanh", tanh, Some(f64::tanh), vectors::TANH);
        check1("atan", atan, Some(f64::atan), vectors::ATAN);
        check2("atan2", atan2, f64::atan2, vectors::ATAN2);
        check2("pow", pow, f64::powf, vectors::POW);
        check1("asin", asin, Some(f64::asin), vectors::ASIN);
        check1("acos", acos, Some(f64::acos), vectors::ACOS);
        check1("log10", log10, Some(f64::log10), vectors::LOG10);
        check1("cbrt", cbrt, Some(f64::cbrt), vectors::CBRT);
        // the Zig's NaN for two finite numbers is the defect ZMATH-HYPOT-01 repairs, and no reference
        let (wrong, right): (Vec<_>, Vec<_>) = vectors::HYPOT.iter().partition(|&&(a, b, want)| {
            f64::from_bits(a).is_finite() && f64::from_bits(b).is_finite() && f64::from_bits(want).is_nan()
        });
        assert_eq!(wrong.len(), 8);
        check2("hypot", hypot, f64::hypot, &right);
    }

    #[test]
    fn the_constants_the_zig_compiler_folds() {
        // @exp(-1.0) in umap.zig and @log(2.0) in tree.zig, computed by the Zig compiler (vectors::FOLDED)
        assert_eq!(exp(-1.0).to_bits(), vectors::FOLDED_EXP_MINUS_1);
        assert_eq!(log(2.0).to_bits(), vectors::FOLDED_LOG_2);
        // rem_pio2.zig's multiples, which the Zig computes at compile time in 128 bits
        for (k, (p, t)) in vectors::FOLDED_PIO2.iter().enumerate() {
            let kf = f64::from(u32::try_from(k + 1).unwrap_or(0));
            assert_eq!((kf * PIO2_1).to_bits(), *p, "{} * pio2_1", k + 1);
            assert_eq!((kf * PIO2_1T).to_bits(), *t, "{} * pio2_1t", k + 1);
        }
    }

    #[test]
    fn frexp_and_ldexp_round_trip() {
        for &u in &[0x0000_0000_0000_0001u64, 0x000F_FFFF_FFFF_FFFF, 0x0010_0000_0000_0000, 0x3FF0_0000_0000_0000, 0x7FEF_FFFF_FFFF_FFFF] {
            let x = f64::from_bits(u);
            let (s, e) = frexp(x);
            assert!((0.5..1.0).contains(&s), "{x:e}");
            assert_eq!(ldexp(s, e).to_bits(), u);
        }
        assert_eq!(ldexp(1.0, 1024), f64::INFINITY);
        assert_eq!(ldexp(1.0, -1075), 0.0);
        assert_eq!(ldexp(1.0, -1074).to_bits(), 1);
    }
}
