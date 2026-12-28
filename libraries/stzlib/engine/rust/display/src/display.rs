//! The display group: numbers, percentages and byte sizes written as text, bars, progress bars, tree prefixes and
//! rulers -- ported from `engine/src/display.zig` at stzlib 9f08c4dec, function by function, and, for the numbers,
//! from the part of Zig 0.15.2's `std/fmt/float.zig` that display.zig's `"{d:.[1]}"` runs (`round` and
//! `formatDecimal`): a double is written from its SHORTEST decimal digits, rounded half up at the last decimal asked,
//! so 0.125 to 2 decimals is 0.13 and 1e23 is 1 and 23 zeros -- not the double's exact value rounded.
//!
//! The box-drawing characters of `tree_prefix` and `ruler` are UTF-8, 3 bytes each.
//!
//! Differences from the Zig column, each in the group's report:
//! * every answer is whole. `format_number` writes into a 64-byte buffer and answers "" when the text is longer
//!   (1e50 to 15 decimals is 67 bytes); the bridge gives `tree_prefix` 256 bytes and the bars and the ruler 4,096 on
//!   its stack, and display.zig writes past them with no check;
//! * a character code past 255 or below 0 is refused (the seam reads it as a u16, this file checks the byte); the
//!   bridge's `@intFromFloat` into a u8 stops the host there;
//! * the smallest i64, whose negation overflows, is refused by `format_int_grouped` and `format_bytes`, and a bar
//!   whose ratio is NaN is refused by `bar_chart`; Zig stops the host on each;
//! * an answer longer than the longest text Haro's seam carries (4,294,967,295 bytes) is refused: a ruler or a tree
//!   prefix past that is asked for by a width or depth near 2^31.

use stz_seam::exact_i64;

// ---- Zig 0.15.2's decimal writing of a double --------------------------------------------------------------------------

/// A finite double as `std.fmt.float.binaryToDecimal` answers it: the shortest decimal digits that read back as the
/// double, as one integer, the power of ten that scales them, and the sign bit.
struct Decimal {
    mantissa: u64,
    exponent: i32,
    sign: bool,
}

/// The shortest digits. Rust's `{:e}` writes the shortest digits that read back as the double, and of those the
/// closest (Grisu with a Dragon fallback), as ryu chooses them; zero is mantissa 0, exponent 0, as in ryu.
fn shortest(v: f64) -> Decimal {
    let sign = v.is_sign_negative();
    if v == 0.0 {
        return Decimal { mantissa: 0, exponent: 0, sign };
    }
    let s = format!("{:e}", v.abs());
    let (digits, exp) = s.split_once('e').unwrap_or((s.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let mut mantissa: u64 = 0;
    let mut n: i32 = 0;
    for b in digits.bytes().filter(|b| b.is_ascii_digit()) {
        mantissa = mantissa * 10 + u64::from(b - b'0');
        n += 1;
    }
    Decimal { mantissa, exponent: exp - (n - 1), sign }
}

fn decimal_length(v: u64) -> usize {
    let mut n = 1;
    let mut x = v;
    while x >= 10 {
        x /= 10;
        n += 1;
    }
    n
}

/// `isPowerOf10` as Zig 0.15.2 writes it: it tests EVERY digit for 0, the leading one included, so it answers true
/// for 0 only and the branch that asks it never runs. Kept for sameness.
fn is_power_of_10(n: u64) -> bool {
    let mut x = n;
    while x != 0 {
        if x % 10 != 0 {
            return false;
        }
        x /= 10;
    }
    true
}

/// `round(.decimal, precision)`: the digits past the decimal asked are dropped, all but the first, which rounds the
/// last kept digit up when it is 5 or more (and is otherwise left for `format_decimal` to cut).
fn round(f: Decimal, precision: usize) -> Decimal {
    let mut round_digit: usize = 0;
    let mut output = f.mantissa;
    let mut exp = f.exponent;
    let olength = decimal_length(output);
    if f.exponent > 0 {
        round_digit = (olength - 1) + precision + usize::try_from(f.exponent).unwrap_or(0);
    } else {
        let min_exp_required = usize::try_from(-i64::from(f.exponent)).unwrap_or(0);
        if precision + olength > min_exp_required {
            round_digit = precision + olength - min_exp_required;
        }
    }
    if round_digit < olength {
        for _ in round_digit + 1..olength {
            output /= 10;
            exp += 1;
        }
        if output % 10 >= 5 {
            output /= 10;
            output += 1;
            exp += 1;
            if is_power_of_10(output) {
                output /= 10;
                exp += 1;
            }
        }
    }
    Decimal { mantissa: output, exponent: exp, sign: f.sign }
}

/// `formatDecimal`'s last step: the decimals after `dp_index` padded with zeros or cut to `precision`, the point
/// dropped when it is 0.
fn cut(out: &mut Vec<u8>, dp_index: usize, precision: usize) {
    let end = dp_index + precision;
    if out.len() < end {
        out.resize(end, b'0');
    }
    out.truncate(end - usize::from(precision == 0));
}

/// `formatDecimal` with a precision, after `round`.
fn format_decimal(f: &Decimal, precision: usize) -> Vec<u8> {
    let digits = f.mantissa.to_string().into_bytes();
    let olength = digits.len();
    let mut out = Vec::new();
    if f.sign {
        out.push(b'-');
    }
    let dp_offset = i64::from(f.exponent) + i64::try_from(olength).unwrap_or(0);
    if dp_offset <= 0 {
        // 0.000001234
        out.extend_from_slice(b"0.");
        let dp_index = out.len();
        let zeros = usize::try_from(-dp_offset).unwrap_or(0);
        out.resize(out.len() + zeros, b'0');
        out.extend_from_slice(&digits);
        cut(&mut out, dp_index, precision);
    } else {
        let dp = usize::try_from(dp_offset).unwrap_or(0);
        if dp >= olength {
            // 123456000
            out.extend_from_slice(&digits);
            out.resize(out.len() + (dp - olength), b'0');
            if precision != 0 {
                out.push(b'.');
                out.resize(out.len() + precision, b'0');
            }
        } else {
            // 12345.6789
            out.extend_from_slice(&digits[..dp]);
            out.push(b'.');
            let dp_index = out.len();
            out.extend_from_slice(&digits[dp..]);
            cut(&mut out, dp_index, precision);
        }
    }
    out
}

/// `std.fmt.float.render(.decimal, precision)`: NaN and the infinities as `copySpecialStr` writes them (the sign bit,
/// then nan or inf), every other double from its shortest digits.
fn render(v: f64, precision: usize) -> Vec<u8> {
    if !v.is_finite() {
        let mut out = Vec::new();
        if v.is_sign_negative() {
            out.push(b'-');
        }
        out.extend_from_slice(if v.is_nan() { b"nan" } else { b"inf" });
        return out;
    }
    format_decimal(&round(shortest(v), precision), precision)
}

// ---- the group ---------------------------------------------------------------------------------------------------------

/// The longest text Haro's seam carries: its length crosses as a u32.
fn fits(len: usize) -> Result<(), String> {
    if u32::try_from(len).is_ok() {
        Ok(())
    } else {
        Err(format!("the answer would be {len} bytes, past the longest text Haro holds (4,294,967,295 bytes)"))
    }
}

/// A character code as the byte the bridge's `@intFromFloat(..) : u8` reads.
fn byte(code: u16, what: &str) -> Result<u8, String> {
    u8::try_from(code).map_err(|_| format!("the {what} code {code} is no byte (0 to 255)"))
}

/// A positive i32 as a size (the callers test it first).
fn size(n: i32) -> usize {
    usize::try_from(n).unwrap_or(0)
}

/// `@intFromFloat` into a size: the whole part of a double from 0 up; None for NaN.
fn whole(x: f64) -> Option<usize> {
    exact_i64(x.trunc()).and_then(|n| usize::try_from(n).ok())
}

/// The digit of `d % 10`.
fn digit(d: u64) -> u8 {
    b'0' + u8::try_from(d % 10).unwrap_or(0)
}

/// `val`'s magnitude, as display.zig takes it with `-val`: refused for the smallest i64, whose negation overflows.
fn magnitude(val: i64) -> Result<i64, String> {
    if val < 0 {
        val.checked_neg().ok_or_else(|| format!("{val} has no negation in a 64-bit integer, which display.zig takes"))
    } else {
        Ok(val)
    }
}

pub fn format_number(val: f64, decimals: i32) -> Vec<u8> {
    let d = if decimals < 0 {
        0
    } else if decimals > 15 {
        15
    } else {
        size(decimals)
    };
    render(val, d)
}

pub fn format_int_grouped(val: i64, sep: u16, group_size: i32) -> Result<Vec<u8>, String> {
    let sep = byte(sep, "separator")?;
    if group_size <= 0 {
        return Ok(Vec::new());
    }
    let gs = size(group_size);
    let negative = val < 0;
    let mut n = magnitude(val)?.unsigned_abs();
    let mut digits: Vec<u8> = Vec::new();
    if n == 0 {
        digits.push(b'0');
    } else {
        while n > 0 {
            digits.push(digit(n));
            n /= 10;
        }
    }
    let mut out = Vec::new();
    if negative {
        out.push(b'-');
    }
    let mut i = digits.len();
    while i > 0 {
        i -= 1;
        out.push(digits[i]);
        if i > 0 && i % gs == 0 {
            out.push(sep);
        }
    }
    Ok(out)
}

pub fn format_percent(val: f64, decimals: i32) -> Vec<u8> {
    let pct = val * 100.0;
    // display.zig answers "" when format_number does, which is only when its 64-byte buffer is too small: never here
    let mut out = format_number(pct, decimals);
    out.push(b'%');
    out
}

pub fn format_bytes(bytes_val: i64) -> Result<Vec<u8>, String> {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    // @floatFromInt: the nearest double, as `as` gives it (2^63 - 1 becomes 2^63)
    let mut val = magnitude(bytes_val)? as f64;
    let mut unit_idx = 0;
    while val >= 1024.0 && unit_idx < UNITS.len() - 1 {
        val /= 1024.0;
        unit_idx += 1;
    }
    let prec = if unit_idx == 0 { 0 } else { 1 };
    let mut out = Vec::new();
    if bytes_val < 0 {
        out.push(b'-');
    }
    out.extend_from_slice(&render(val, prec));
    out.push(b' ');
    out.extend_from_slice(UNITS[unit_idx].as_bytes());
    Ok(out)
}

/// `width * val / max` places filled (cut toward zero), the rest empty; a value below 0 is 0 and above max is max.
pub fn bar_chart(val: f64, max_val: f64, width: i32, fill: u16, empty: u16) -> Result<Vec<u8>, String> {
    let f = byte(fill, "fill")?;
    let e = byte(empty, "empty")?;
    if width <= 0 || max_val <= 0.0 {
        return Ok(Vec::new());
    }
    let w = size(width);
    let ratio = if val < 0.0 {
        0.0
    } else if val > max_val {
        1.0
    } else {
        val / max_val
    };
    // ratio lies in 0..=1, so the count is at most w -- or it is NaN (a NaN value or maximum, or infinity over
    // infinity), where Zig's @intFromFloat stops the host
    let filled = whole(ratio * f64::from(width))
        .ok_or_else(|| format!("the bar of {val} out of {max_val} has no length (the ratio is NaN)"))?;
    let mut out = stz_seam::room(Some(w))?;
    out.resize(filled, f);
    out.resize(w, e);
    Ok(out)
}

pub fn progress_bar(current: i64, total: i64, width: i32) -> Result<Vec<u8>, String> {
    if width <= 2 || total <= 0 {
        return Ok(Vec::new());
    }
    let w = size(width);
    let inner = w - 2;
    let c = if current < 0 {
        0
    } else if current > total {
        total
    } else {
        current
    };
    // @floatFromInt of both: the nearest doubles, as `as` gives them; rounding keeps c <= total, so the ratio is in
    // 0..=1 and the count is whole and at most inner
    let ratio = c as f64 / total as f64;
    let filled = whole(ratio * f64::from(width - 2)).unwrap_or(0);
    let mut out = stz_seam::room(Some(w))?;
    out.push(b'[');
    out.resize(1 + filled, b'#');
    out.resize(1 + inner, b'-');
    out.push(b']');
    Ok(out)
}

const PIPE: &[u8] = b"\xe2\x94\x82";
const ELBOW: &[u8] = b"\xe2\x94\x94";
const TEE: &[u8] = b"\xe2\x94\x9c";
const DASH: &[u8] = b"\xe2\x94\x80";
const CROSS: &[u8] = b"\xe2\x94\xbc";

/// `depth - 1` times a pipe and 3 spaces, then an elbow (last) or a tee, two dashes and a space.
pub fn tree_prefix(depth: i32, is_last: i32) -> Result<Vec<u8>, String> {
    if depth <= 0 {
        return Ok(Vec::new());
    }
    let d = size(depth);
    let len = (d - 1) * 6 + 10;
    fits(len)?;
    let mut out = stz_seam::room(Some(len))?;
    for _ in 0..d - 1 {
        out.extend_from_slice(PIPE);
        out.extend_from_slice(b"   ");
    }
    out.extend_from_slice(if is_last != 0 { ELBOW } else { TEE });
    out.extend_from_slice(DASH);
    out.extend_from_slice(DASH);
    out.push(b' ');
    Ok(out)
}

/// `width` places: a pipe every `major` (10 for 0 or less), a cross every `major / 2` from a major of 4, else a dash.
pub fn ruler(width: i32, major: i32) -> Result<Vec<u8>, String> {
    if width <= 0 {
        return Ok(Vec::new());
    }
    let w = size(width);
    let m = if major <= 0 { 10 } else { size(major) };
    fits(w * 3)?;
    let mut out = stz_seam::room(Some(w * 3))?;
    for i in 0..w {
        // m / 2 is 0 only for m = 1, where i % 1 == 0 has taken the first branch
        let tick = if i % m == 0 {
            PIPE
        } else if i % (m / 2) == 0 && m >= 4 {
            CROSS
        } else {
            DASH
        };
        out.extend_from_slice(tick);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(v: f64, d: i32) -> String {
        String::from_utf8(format_number(v, d)).unwrap()
    }

    #[test]
    fn the_zig_files_tests() {
        assert_eq!(num(3.14159, 2), "3.14");
        assert_eq!(num(42.789, 0), "43");
        assert_eq!(format_int_grouped(1234567, 44, 3).unwrap(), b"1,234,567");
        assert_eq!(format_int_grouped(-1234567, 44, 3).unwrap(), b"-1,234,567");
        assert_eq!(format_percent(0.856, 1), b"85.6%");
        assert_eq!(format_percent(1.0, 0), b"100%");
        assert_eq!(format_bytes(1536).unwrap(), b"1.5 KB");
        assert_eq!(format_bytes(0).unwrap(), b"0 B");
        assert_eq!(format_bytes(-1536).unwrap(), b"-1.5 KB");
        assert_eq!(bar_chart(7.0, 10.0, 10, 35, 46).unwrap(), b"#######...");
        assert_eq!(progress_bar(5, 10, 12).unwrap(), b"[#####-----]");
        assert_eq!(tree_prefix(2, 0).unwrap(), b"\xe2\x94\x82   \xe2\x94\x9c\xe2\x94\x80\xe2\x94\x80 ");
        assert_eq!(ruler(10, 5).unwrap().len(), 30);
        assert_eq!(ruler(5, -1).unwrap().len(), 15);
    }

    /// Zig's rounding of the shortest digits, half up, where the double's exact value would round the other way.
    #[test]
    fn rounds_the_shortest_digits_half_up() {
        assert_eq!(num(0.125, 2), "0.13");
        assert_eq!(num(2.5, 0), "3");
        assert_eq!(num(-2.5, 0), "-3");
        assert_eq!(num(1.005, 2), "1.01");
        assert_eq!(num(9.995, 2), "10.00");
        assert_eq!(num(-0.001, 2), "-0.00");
        assert_eq!(num(0.0006, 2), "0.00");
        assert_eq!(num(0.006, 2), "0.01");
        assert_eq!(num(1e23, 0), "100000000000000000000000");
        assert_eq!(num(0.0, 2), "0.00");
        assert_eq!(num(f64::INFINITY, 2), "inf");
        assert_eq!(format_bytes(1280).unwrap(), b"1.3 KB");
        assert!(format_bytes(i64::MIN).is_err());
        assert_eq!(format_bytes(i64::MAX).unwrap(), b"8192.0 PB");
        assert!(bar_chart(f64::NAN, 10.0, 4, 35, 46).is_err());
    }
}
