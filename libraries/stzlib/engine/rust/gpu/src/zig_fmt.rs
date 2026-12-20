//! Zig 0.15's `{d:.N}` of an f64, written once for the files that write numbers as the Zig does: gpu_scene.rs (the
//! SVG tier) and gpu_text.rs (glyph outlines). Its own file because stz_gui compiles gpu_text.rs a second time by
//! path, as gui_font.zig compiles gpu_text.zig, and so compiles this file with it, without the rest of the scene.
//! Moved here from gpu_scene.rs unchanged (2026-12-20).

fn is_power_of_10(n: u64) -> bool {
    let mut n = n;
    while n != 0 {
        if n % 10 != 0 {
            return false;
        }
        n /= 10;
    }
    true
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

/// The shortest decimal digits that read back as `v` (finite, not negative), as Zig's Ryu answers them: the digits
/// as an integer and the power of ten of the last one; (0, 0) for zero.
fn shortest_digits(v: f64) -> (u64, i32) {
    if v == 0.0 {
        return (0, 0);
    }
    // Rust's `{:e}` without a precision is the shortest round-trip representation, d.ddde<exp>
    let s = format!("{v:e}");
    let (mant, exp) = s.split_once('e').unwrap_or((&s, "0"));
    let digits: String = mant.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let e: i32 = exp.parse().unwrap_or(0);
    let len = i32::try_from(digits.len()).unwrap_or(0);
    (digits.parse().unwrap_or(0), e - (len - 1))
}

/// Zig 0.15's `{d:.N}` of an f64 (std.fmt.float, decimal mode with a precision), with no buffer limit: the shortest
/// digits, rounded HALF UP at the N-th decimal (Zig's `round`, which rounds the shortest digits, not the exact value),
/// then written with exactly N decimals; "nan" and "inf" with their sign.
pub fn zig_decimal(v: f64, prec: usize) -> String {
    let sign = v.is_sign_negative();
    let mut buf: Vec<u8> = Vec::new();
    if sign {
        buf.push(b'-');
    }
    if v.is_nan() || v.is_infinite() {
        buf.extend_from_slice(if v.is_nan() { b"nan" } else { b"inf" });
        return String::from_utf8(buf).unwrap_or_default();
    }
    let (mut mant, mut exp) = shortest_digits(v.abs());

    // round(.decimal, prec)
    let olength = decimal_length(mant);
    let mut round_digit: usize = 0;
    if exp > 0 {
        round_digit = (olength - 1) + prec + usize::try_from(exp).unwrap_or(0);
    } else {
        let min_exp_required = usize::try_from(-exp).unwrap_or(0);
        if prec + olength > min_exp_required {
            round_digit = prec + olength - min_exp_required;
        }
    }
    if round_digit < olength {
        for _ in round_digit + 1..olength {
            mant /= 10;
            exp += 1;
        }
        if mant % 10 >= 5 {
            mant /= 10;
            mant += 1;
            exp += 1;
            // e.g. 9999 -> 10000
            if is_power_of_10(mant) {
                mant /= 10;
                exp += 1;
            }
        }
    }

    // formatDecimal
    let digits = mant.to_string().into_bytes();
    let olength = digits.len();
    let dp_offset = i64::from(exp) + i64::try_from(olength).unwrap_or(0);
    let cut = |buf: &mut Vec<u8>, dp_index: usize| {
        let written = buf.len() - dp_index;
        if prec > written {
            buf.resize(dp_index + prec, b'0');
        }
        buf.truncate(dp_index + prec - usize::from(prec == 0));
    };
    if dp_offset <= 0 {
        // 0.000001234
        buf.extend_from_slice(b"0.");
        let dp_index = buf.len();
        let zeros = usize::try_from(-dp_offset).unwrap_or(0);
        buf.resize(buf.len() + zeros, b'0');
        buf.extend_from_slice(&digits);
        cut(&mut buf, dp_index);
    } else {
        let dp = usize::try_from(dp_offset).unwrap_or(0);
        if dp >= olength {
            // 123456000
            buf.extend_from_slice(&digits);
            buf.resize(buf.len() + (dp - olength), b'0');
            if prec != 0 {
                buf.push(b'.');
                buf.resize(buf.len() + prec, b'0');
            }
        } else {
            // 12345.6789
            buf.extend_from_slice(&digits[..dp]);
            buf.push(b'.');
            let dp_index = buf.len();
            buf.extend_from_slice(&digits[dp..]);
            cut(&mut buf, dp_index);
        }
    }
    String::from_utf8(buf).unwrap_or_default()
}
