//! The conversions, the sort and the UTF-8 helpers every part of the PDF reader shares, so that no part of it writes
//! an `as` that narrows (the desk's rule) and every part converts exactly as the Zig does:
//!
//! * `f32_of` is Zig's `@floatCast` from f64 to f32 (and Rust's `as f32`): IEEE round to nearest, ties to even;
//! * `u32_of`, `i32_of`, `usize_of`, `u8_of`, `u16_of`, `i64_of` are Zig's `@intFromFloat`: the value truncated
//!   toward zero, and a value the type cannot hold STOPS -- in Zig the host, here the call, which the seam refuses
//!   (a panic is a refusal: stz_seam). The `try_*` forms answer None instead, for a caller that guards;
//! * `f64_of_usize`, `f32_of_usize`, `f32_of_u32`, `f32_of_i32`, `f32_of_i64` are Zig's `@floatFromInt`;
//! * `sort_lt` is Zig's `std.mem.sort` with a less-than function: stable. Rust's own sort may stop on a comparison
//!   that is no strict weak order (a tolerance, a NaN); this one never does, and for a comparison that IS one it
//!   gives the Zig's order exactly;
//! * `cps`, `cp_count`, `decode1`, `seq_len`, `push_cp` are std.unicode's Utf8View (validating), utf8CountCodepoints,
//!   utf8Decode, utf8ByteSequenceLength and utf8Encode.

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

fn stop(what: &str, x: f64) -> ! {
    panic!("pdf: the number {x} does not fit {what}")
}

macro_rules! int_of {
    ($name:ident, $try_name:ident, $t:ty, $lo:expr, $hi:expr) => {
        /// Zig's @intFromFloat into this type: truncated toward zero; a value outside the type stops the call.
        pub fn $name(x: f64) -> $t {
            $try_name(x).unwrap_or_else(|| stop(stringify!($t), x))
        }
        /// The same, None for a value outside the type (or NaN).
        pub fn $try_name(x: f64) -> Option<$t> {
            let t = x.trunc();
            // the bounds are the type's range as doubles; a whole double inside them converts exactly
            if t >= $lo && t <= $hi {
                // exact: t is whole and inside the type's range, checked just above
                Some(t as $t)
            } else {
                None
            }
        }
    };
}

int_of!(u8_of, try_u8, u8, 0.0, 255.0);
int_of!(u16_of, try_u16, u16, 0.0, 65535.0);
int_of!(u32_of, try_u32, u32, 0.0, 4_294_967_295.0);
int_of!(i32_of, try_i32, i32, -2_147_483_648.0, 2_147_483_647.0);
// the largest double below 2^63 and 2^64: 2^63 and 2^64 themselves do not fit
int_of!(i64_of, try_i64, i64, -9_223_372_036_854_775_808.0, 9_223_372_036_854_774_784.0);
int_of!(usize_of, try_usize, usize, 0.0, 18_446_744_073_709_549_568.0);

/// Zig's @floatFromInt of a usize into an f64 (exact below 2^53).
pub fn f64_of_usize(n: usize) -> f64 {
    let n = u64::try_from(n).unwrap_or(u64::MAX);
    let hi = u32::try_from(n >> 32).unwrap_or(u32::MAX);
    let lo = u32::try_from(n & 0xffff_ffff).unwrap_or(u32::MAX);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

/// Zig's @floatFromInt of a usize into an f32.
pub fn f32_of_usize(n: usize) -> f32 {
    f32_of(f64_of_usize(n))
}

/// Zig's @floatFromInt of a u32 into an f32 (one rounding: a u32 is exact as an f64).
pub fn f32_of_u32(n: u32) -> f32 {
    f32_of(f64::from(n))
}

pub fn f32_of_i32(n: i32) -> f32 {
    f32_of(f64::from(n))
}

/// Zig's @floatFromInt of an i64 into an f64.
pub fn f64_of_i64(n: i64) -> f64 {
    if n >= 0 {
        f64_of_usize(usize::try_from(n).unwrap_or(usize::MAX))
    } else {
        -f64_of_usize(usize::try_from(n.unsigned_abs()).unwrap_or(usize::MAX))
    }
}

pub fn f32_of_i64(n: i64) -> f32 {
    f32_of(f64_of_i64(n))
}

/// Zig's std.mem.sort: stable, in place, by a less-than function. Never stops on an inconsistent comparison.
pub fn sort_lt<T: Clone>(v: &mut [T], mut lt: impl FnMut(&T, &T) -> bool) {
    let n = v.len();
    if n < 2 {
        return;
    }
    // insertion sort for short runs, then bottom-up merges: stable, as a right element moves left only when it is
    // strictly less
    const RUN: usize = 16;
    let mut start = 0;
    while start < n {
        let end = (start + RUN).min(n);
        for i in (start + 1)..end {
            let mut j = i;
            while j > start && lt(&v[j], &v[j - 1]) {
                v.swap(j, j - 1);
                j -= 1;
            }
        }
        start = end;
    }
    let mut width = RUN;
    let mut buf: Vec<T> = Vec::with_capacity(n);
    while width < n {
        let mut lo = 0;
        while lo < n {
            let mid = (lo + width).min(n);
            let hi = (lo + 2 * width).min(n);
            if mid < hi {
                buf.clear();
                let (mut i, mut j) = (lo, mid);
                while i < mid && j < hi {
                    if lt(&v[j], &v[i]) {
                        buf.push(v[j].clone());
                        j += 1;
                    } else {
                        buf.push(v[i].clone());
                        i += 1;
                    }
                }
                buf.extend_from_slice(&v[i..mid]);
                buf.extend_from_slice(&v[j..hi]);
                v[lo..hi].clone_from_slice(&buf);
            }
            lo = hi;
        }
        width *= 2;
    }
}

/// The code points of a text when it is valid UTF-8 (std.unicode.Utf8View.init), else None.
pub fn cps(t: &[u8]) -> Option<impl Iterator<Item = u32> + '_> {
    std::str::from_utf8(t).ok().map(|s| s.chars().map(u32::from))
}

/// The code points with the byte where each starts, of a valid UTF-8 text; None when it is not valid.
pub fn cp_indices(t: &[u8]) -> Option<impl Iterator<Item = (usize, u32)> + '_> {
    std::str::from_utf8(t).ok().map(|s| s.char_indices().map(|(i, c)| (i, u32::from(c))))
}

/// std.unicode.utf8CountCodepoints: None for a text that is not valid UTF-8.
pub fn cp_count(t: &[u8]) -> Option<usize> {
    std::str::from_utf8(t).ok().map(|s| s.chars().count())
}

/// std.unicode.utf8ByteSequenceLength: the length a first byte announces; None for a byte no sequence starts with.
pub fn seq_len(b: u8) -> Option<usize> {
    match b {
        0x00..=0x7f => Some(1),
        0xc0..=0xdf => Some(2),
        0xe0..=0xef => Some(3),
        0xf0..=0xf7 => Some(4),
        _ => None,
    }
}

/// std.unicode.utf8Decode of one whole sequence: None when it is not one valid code point.
pub fn decode1(s: &[u8]) -> Option<u32> {
    let st = std::str::from_utf8(s).ok()?;
    let mut it = st.chars();
    let c = it.next()?;
    if it.next().is_some() {
        return None;
    }
    Some(u32::from(c))
}

/// std.unicode.utf8Encode, appended; a code point that is no character (a surrogate, past U+10FFFF) appends nothing
/// and answers false (the Zig's error).
pub fn push_cp(out: &mut Vec<u8>, cp: u32) -> bool {
    match char::from_u32(cp) {
        Some(c) => {
            let mut b = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut b).as_bytes());
            true
        }
        None => false,
    }
}

/// The UTF-8 of one code point (empty for one that is no character).
pub fn utf8_of(cp: u32) -> Vec<u8> {
    let mut v = Vec::new();
    push_cp(&mut v, cp);
    v
}

/// std.mem.indexOf: the first place `needle` occurs in `hay`, from `from` (indexOfPos).
pub fn index_of_pos(hay: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return if from <= hay.len() { Some(from) } else { None };
    }
    if from >= hay.len() || needle.len() > hay.len() - from {
        return None;
    }
    hay[from..].windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

pub fn index_of(hay: &[u8], needle: &[u8]) -> Option<usize> {
    index_of_pos(hay, 0, needle)
}

/// std.mem.lastIndexOf.
pub fn last_index_of(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(hay.len());
    }
    if needle.len() > hay.len() {
        return None;
    }
    hay.windows(needle.len()).rposition(|w| w == needle)
}

/// std.mem.trim of the bytes in `set` at both ends.
pub fn trim_set<'a>(t: &'a [u8], set: &[u8]) -> &'a [u8] {
    let start = t.iter().position(|b| !set.contains(b)).unwrap_or(t.len());
    let end = t.iter().rposition(|b| !set.contains(b)).map_or(start, |e| e + 1);
    &t[start..end.max(start)]
}

/// std.mem.replaceOwned: every occurrence of `from` replaced by `to`, left to right, not overlapping.
pub fn replace_all(t: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    if from.is_empty() {
        return t.to_vec();
    }
    let mut out = Vec::with_capacity(t.len());
    let mut i = 0;
    while i < t.len() {
        if t.len() - i >= from.len() && &t[i..i + from.len()] == from {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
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
    fn sort_is_stable() {
        let mut v = vec![(2, 'a'), (1, 'b'), (2, 'c'), (1, 'd'), (0, 'e')];
        sort_lt(&mut v, |a, b| a.0 < b.0);
        assert_eq!(v, vec![(0, 'e'), (1, 'b'), (1, 'd'), (2, 'a'), (2, 'c')]);
    }
}
