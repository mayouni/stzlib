//! stz_gpunum: the number conversions the GPU plane makes, written so that no `as` narrows (the desk's rule) and each
//! converts as the Zig does.
//!
//! A crate of its own, pure (the standard library and stz_seam's two exact conversions, no C, no call to the system),
//! so that both sides of the GPU plane read the same file (RUSTPORT-WASM-01): stz_gpucore re-exports it as
//! `stz_gpucore::num`, the path every GPU file has always named, and stz_wgsl -- the transpiler and the interpreter,
//! which stz.wasm compiles in for wasm32 where stz_gpucore's wgpu loader cannot go -- takes it directly. The file was
//! stz_gpucore's `src/num.rs` until then, moved here unchanged below this paragraph.
//!
//! * `f32_of` is Zig's `@floatCast` from f64 to f32: IEEE round to nearest, ties to even, a value past f32 becoming
//!   an infinity (the algorithm of stz_file's pdf/num.rs, kept the same);
//! * `cut_i64`, `cut_u64`, `cut_usize`, `cut_u32`, `cut_i32` are Zig's `@intFromFloat`: the value cut toward zero.
//!   A value the type cannot hold (NaN, an infinity, past the type) STOPS the host in the Zig; here it is an Err
//!   whose text the native refuses with;
//! * `f64_of_usize`, `f64_of_u64`, `f64_of_i64` are Zig's `@floatFromInt`, exact below 2^53 (every size and count
//!   here).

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

fn no_value(what: &str, x: f64, of: &str) -> String {
    format!("{what} is {x}, which has no value of {of} (the Zig's @intFromFloat stops the host there)")
}

/// `x` cut toward zero as an i64.
pub fn cut_i64(x: f64, what: &str) -> Result<i64, String> {
    stz_seam::exact_i64(x.trunc()).ok_or_else(|| no_value(what, x, "a 64-bit integer"))
}

/// `x` cut toward zero as a u64.
pub fn cut_u64(x: f64, what: &str) -> Result<u64, String> {
    stz_seam::exact_u64(x.trunc()).ok_or_else(|| no_value(what, x, "a 64-bit unsigned integer"))
}

/// `x` cut toward zero as a size.
pub fn cut_usize(x: f64, what: &str) -> Result<usize, String> {
    let v = cut_u64(x, what)?;
    usize::try_from(v).map_err(|_| no_value(what, x, "a size of this machine"))
}

/// `x` cut toward zero as a u32.
pub fn cut_u32(x: f64, what: &str) -> Result<u32, String> {
    let v = cut_i64(x, what)?;
    u32::try_from(v).map_err(|_| no_value(what, x, "a 32-bit unsigned integer"))
}

/// `x` cut toward zero as an i32.
pub fn cut_i32(x: f64, what: &str) -> Result<i32, String> {
    let v = cut_i64(x, what)?;
    i32::try_from(v).map_err(|_| no_value(what, x, "a 32-bit integer"))
}

/// A u64 as the nearest double (exact below 2^53).
pub fn f64_of_u64(n: u64) -> f64 {
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xffff_ffff).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// A size as the nearest double (exact below 2^53).
pub fn f64_of_usize(n: usize) -> f64 {
    f64_of_u64(u64::try_from(n).unwrap_or(u64::MAX))
}

/// An i64 as the nearest double (exact below 2^53 in magnitude).
pub fn f64_of_i64(n: i64) -> f64 {
    let m = f64_of_u64(n.unsigned_abs());
    if n < 0 { -m } else { m }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f32_of_rounds_as_the_cast_does() {
        let xs = [
            0.0, -0.0, 1.0, 0.1, 1.0 / 3.0, 612.0, 792.5, 1e-40, 1e-45, 3.4028235677973366e38, 3.4028236e38, 1e39,
            -2.5e-38, 16777217.0, 16777219.0, 0.30000001192092896, f64::INFINITY, f64::MIN_POSITIVE,
        ];
        for x in xs {
            // the reference conversion, in a test only
            let want = x as f32;
            assert_eq!(f32_of(x).to_bits(), want.to_bits(), "{x}");
        }
        assert!(f32_of(f64::NAN).is_nan());
    }

    #[test]
    fn cuts_go_toward_zero_and_refuse_what_does_not_fit() {
        assert_eq!(cut_i64(-2.9, "x"), Ok(-2));
        assert_eq!(cut_u32(7.99, "x"), Ok(7));
        assert!(cut_u32(-1.0, "x").is_err());
        assert!(cut_u32(4_294_967_296.0, "x").is_err());
        assert!(cut_i32(f64::NAN, "x").is_err());
        assert!(cut_usize(f64::INFINITY, "x").is_err());
        assert_eq!(f64_of_usize(1 << 40), 1_099_511_627_776.0);
    }
}
