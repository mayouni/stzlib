//! The number conversions every part of stz_sound shares, written once so no part writes an `as` that narrows and
//! every part converts as the Zig does:
//!
//! * `f32_of` is Zig's `@floatCast` from f64 to f32: IEEE round to nearest, ties to even;
//! * `f64_of_usize` and `f64_of_u64` are Zig's `@floatFromInt`, the nearest double;
//! * `usize_trunc`, `i16_trunc` are Zig's `@intFromFloat`: truncated toward zero; a value the type cannot hold stops
//!   the Zig host, and answers None here so the caller refuses.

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
    let e = i64::try_from(exp).unwrap_or(0) - 1023;
    let full: u64 = man | (1u64 << 52);
    let fe = e + 127;
    if fe >= 0xff {
        return f32::from_bits(sign | 0x7f80_0000);
    }
    // the low bits of `full` that do not fit: 29 for a normal f32, more for a subnormal one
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
        f32::from_bits(sign | u32::try_from((fe << 23) | (m & 0x7f_ffff)).unwrap_or(0))
    } else {
        f32::from_bits(sign | u32::try_from(m).unwrap_or(0))
    }
}

/// Zig's @floatFromInt of a u64: the nearest double.
pub fn f64_of_u64(n: u64) -> f64 {
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xffff_ffff).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// Zig's @floatFromInt of a usize.
pub fn f64_of_usize(n: usize) -> f64 {
    f64_of_u64(u64::try_from(n).unwrap_or(u64::MAX))
}

/// Zig's @intFromFloat into usize: truncated toward zero; None for NaN or a value outside [0, 2^64).
pub fn usize_trunc(x: f64) -> Option<usize> {
    let t = x.trunc();
    if !(0.0..18_446_744_073_709_551_616.0).contains(&t) {
        return None;
    }
    // below 2^53 a whole double is an exact integer through i64; above it, through the bits of the double
    if t < 9_007_199_254_740_992.0 {
        return stz_seam::exact_i64(t).and_then(|i| usize::try_from(i).ok());
    }
    let b = t.to_bits();
    let exp = i64::try_from((b >> 52) & 0x7ff).unwrap_or(0) - 1075;
    let man = (b & 0x000f_ffff_ffff_ffff) | (1u64 << 52);
    let v = man.checked_shl(u32::try_from(exp).ok()?)?;
    usize::try_from(v).ok()
}

/// Zig's @intFromFloat into i16 of an f32 the caller clamped to [-32767, 32767].
pub fn i16_trunc(x: f32) -> i16 {
    stz_seam::exact_i64(f64::from(x).trunc()).and_then(|i| i16::try_from(i).ok()).unwrap_or(0)
}
