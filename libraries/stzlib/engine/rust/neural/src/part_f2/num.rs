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

/// f64 to f32, rounded to nearest with ties to even: Zig's @floatCast (stz_zmath::float32, ZMATH-SHARED-01).
pub use stz_zmath::float32::f32_of;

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

// ---- compiler_rt: stz_zmath::float32 (ZMATH-SHARED-01) --------------------------------------------------

pub use stz_zmath::float32::{cosf, expf, sinf, tanf};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_of_rounds_as_the_cast_does() {
        let _serial = crate::ocr_error::serial();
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
        let _serial = crate::ocr_error::serial();
        assert_eq!(cut_i64(-2.9, "x").ok(), Some(-2));
        assert_eq!(cut_usize(7.99, "x").ok(), Some(7));
        assert!(cut_usize(-1.0, "x").is_err());
        assert!(cut_usize(f64::NAN, "x").is_err());
        assert!(cut_u8(256.0, "x").is_err());
        assert_eq!(cut_u8(255.5, "x").ok(), Some(255));
    }

    #[test]
    fn clamp_takes_the_upper_bound_for_nan() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(zclamp(f64::NAN, 0.0, 5.0), 5.0);
        assert_eq!(zclamp32(f32::NAN, 1.0, 8.0), 8.0);
        assert_eq!(zclamp(-3.0, 0.0, 5.0), 0.0);
        assert_eq!(zclamp(f64::INFINITY, 0.0, 5.0), 5.0);
    }

    #[test]
    fn the_small_angle_functions_match_the_ported_kernels_at_known_points() {
        let _serial = crate::ocr_error::serial();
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
