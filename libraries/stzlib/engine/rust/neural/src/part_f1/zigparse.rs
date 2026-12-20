//! Zig's `std.fmt.parseInt` (base 10) and `std.fmt.parseFloat` for f32 and f64, as Zig 0.15.2 writes them
//! (lib/std/fmt.zig, lib/std/fmt/parse_float/), for the numbers of a graph's program, its metadata and a direction
//! (part F1), and the boxes and STZ_OCR_CROP_PAD of the OCR pipeline (part F2): the same texts are numbers, the same
//! are refused, and a refusal has Zig's error name, which a sentence of the graph runner shows ("line failed
//! (Overflow): ..."). f32 and f64 share the grammar; only the rounding differs.
//!
//! The integer: an optional '+' or '-', then decimal digits, with '_' allowed between them (never first or last), each
//! step checked against the type's range in Zig's order -- a digit that is no digit is InvalidCharacter, a step past
//! the range is Overflow, whichever comes first; "-0" is 0 for an unsigned type and "-5" is Overflow.
//!
//! The float: an optional sign; then "inf", "infinity" or "nan" in any case (a NaN has no sign); or a decimal number,
//! digits with at most one '.', at least one digit, an optional exponent ('e' or 'E', a sign, at least one digit), '_'
//! only between two digits; or a hexadecimal one ("0x", hex digits with at most one '.', an optional binary exponent
//! after 'p' or 'P'). A decimal number is rounded to the nearest f32, ties to even: Zig's parser and Rust's are both
//! correctly rounded (Zig's is a port of Rust's dec2flt), so the digits Zig accepts are handed to Rust's. The
//! hexadecimal form is Zig's own (parse.zig, convert_hex.zig), ported line by line.

/// Zig's error name for a text that is no number.
pub const INVALID: &str = "InvalidCharacter";
/// Zig's error name for a number past the type's range.
pub const OVERFLOW: &str = "Overflow";

/// parseInt into a type of range lo..=hi (i64, usize, u8, ... all fit an i128).
fn parse_int(s: &[u8], lo: i128, hi: i128) -> Result<i128, &'static str> {
    let Some(&first) = s.first() else { return Err(INVALID) };
    let (neg, rest) = match first {
        b'+' => (false, &s[1..]),
        b'-' => (true, &s[1..]),
        _ => (false, s),
    };
    let (Some(&a), Some(&z)) = (rest.first(), rest.last()) else { return Err(INVALID) };
    if a == b'_' || z == b'_' {
        return Err(INVALID);
    }
    let step = |v: i128| if (lo..=hi).contains(&v) { Ok(v) } else { Err(OVERFLOW) };
    let mut acc: i128 = 0;
    for &c in rest {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return Err(INVALID);
        }
        let digit = i128::from(c - b'0');
        if acc != 0 {
            acc = step(acc * 10)?;
        } else if neg {
            // the first digit of a negative number: 0 - digit
            acc = step(-digit)?;
            continue;
        }
        acc = step(if neg { acc - digit } else { acc + digit })?;
    }
    Ok(acc)
}

/// parseInt(i64, s, 10).
pub fn parse_i64(s: &[u8]) -> Result<i64, &'static str> {
    parse_int(s, i128::from(i64::MIN), i128::from(i64::MAX)).and_then(|v| i64::try_from(v).map_err(|_| OVERFLOW))
}

/// parseInt(usize, s, 10).
pub fn parse_usize(s: &[u8]) -> Result<usize, &'static str> {
    let hi = i128::try_from(usize::MAX).unwrap_or(i128::MAX);
    parse_int(s, 0, hi).and_then(|v| usize::try_from(v).map_err(|_| OVERFLOW))
}

/// parseInt(u8, s, 10).
pub fn parse_u8(s: &[u8]) -> Result<u8, &'static str> {
    parse_int(s, 0, 255).and_then(|v| u8::try_from(v).map_err(|_| OVERFLOW))
}

/// The digits of `s` from `i` in `base` (10 or 16), '_' skipped: (the index after them, the digits read).
fn scan(s: &[u8], mut i: usize, base: u32, mut each: impl FnMut(u32)) -> (usize, usize) {
    let mut n = 0;
    while let Some(&c) = s.get(i) {
        if c == b'_' {
            // skipped; validUnderscores judges it
        } else if let Some(d) = char::from(c).to_digit(base) {
            each(d);
            n += 1;
        } else {
            break;
        }
        i += 1;
    }
    (i, n)
}

/// parse.zig's validUnderscores: every '_' is between two digits of the base.
fn valid_underscores(s: &[u8], base: u32) -> bool {
    let digit = |c: u8| char::from(c).to_digit(base).is_some();
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'_' {
            if i == 0 || i + 1 == s.len() || !digit(s[i - 1]) || !digit(s[i + 1]) {
                return false;
            }
            i += 1;
        }
        i += 1;
    }
    true
}

/// parse.zig's parseScientific from `i` (after the 'e' or 'p'): the exponent, saturating as Zig's does; None without
/// a digit.
fn exponent(s: &[u8], mut i: usize) -> Option<(usize, i64)> {
    let mut neg = false;
    if let Some(&c) = s.get(i)
        && (c == b'-' || c == b'+')
    {
        neg = c == b'-';
        i += 1;
    }
    if !s.get(i).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let mut e: i64 = 0;
    let (end, _) = scan(s, i, 10, |d| {
        if e < 0x1000_0000 {
            e = 10 * e + i64::from(d);
        }
    });
    Some((end, if neg { -e } else { e }))
}

/// A decimal number (no sign): Some(the digits Zig reads, signed, without the separators) when Zig's grammar takes the
/// whole text, else None. Rust's correctly rounded parser then rounds them to the float type.
fn decimal(s: &[u8], negative: bool) -> Option<String> {
    let (mut i, mut n_digits) = scan(s, 0, 10, |_| {});
    if s.get(i) == Some(&b'.') {
        let (j, n) = scan(s, i + 1, 10, |_| {});
        i = j;
        n_digits += n;
    }
    if n_digits == 0 {
        return None;
    }
    if matches!(s.get(i), Some(b'e' | b'E')) {
        let (end, _) = exponent(s, i + 1)?;
        i = end;
    }
    // (Zig counts every '_' its stream skipped, the exponent's too: any '_' in the text asks for the check)
    if i != s.len() || (s.contains(&b'_') && !valid_underscores(s, 10)) {
        return None;
    }
    let mut text: Vec<u8> = Vec::with_capacity(s.len() + 1);
    if negative {
        text.push(b'-');
    }
    text.extend(s.iter().filter(|&&c| c != b'_'));
    String::from_utf8(text).ok()
}

/// parse.zig's min_n_digit_int(u64, 16): 10^15, as Zig computes it for the hexadecimal form too.
const MIN_16_DIGITS: u64 = 1_000_000_000_000_000;

/// A hexadecimal number, the text after "0x": parse.zig's parsePartialNumberBase for base 16, line by line (the
/// mantissa type is u64 for f32 and f64 alike, so the parse is one): (the mantissa, the binary exponent, whether
/// digits were dropped).
fn hexadecimal(s: &[u8]) -> Option<(u64, i64, bool)> {
    const MAX_DIGITS: i64 = 16;
    let mut mantissa: u64 = 0;
    let (mut i, n_int) = scan(s, 0, 16, |d| mantissa = mantissa.wrapping_mul(16).wrapping_add(u64::from(d)));
    // the integer part's digits (Zig's offsetTrue: the offset less the '_' skipped)
    let int_end = n_int;
    let mut n_digits = i64::try_from(n_int).ok()?;
    let mut exp: i64 = 0;
    if s.get(i) == Some(&b'.') {
        let (j, n) = scan(s, i + 1, 16, |d| mantissa = mantissa.wrapping_mul(16).wrapping_add(u64::from(d)));
        i = j;
        let after = i64::try_from(n).ok()?;
        exp = -after;
        n_digits += after;
    }
    exp *= 4;
    if n_digits == 0 {
        return None;
    }
    let mut exp_number: i64 = 0;
    if matches!(s.get(i), Some(b'p' | b'P')) {
        let (end, e) = exponent(s, i + 1)?;
        i = end;
        exp_number = e;
        exp += e;
    }
    if i != s.len() || (s.contains(&b'_') && !valid_underscores(s, 16)) {
        return None;
    }
    let mut many = false;
    if n_digits > MAX_DIGITS {
        n_digits -= MAX_DIGITS;
        // leading zeros (and the point) do not count
        for &c in s {
            if c == b'0' {
                n_digits -= 1;
            } else if c != b'.' && c != b'_' {
                break;
            }
        }
        if n_digits > 0 {
            many = true;
            mantissa = 0;
            // tryParseNDigits: digits while the mantissa is below 10^15, from the start
            let mut k = 0usize;
            let mut true_off = 0usize;
            while mantissa < MIN_16_DIGITS {
                match s.get(k) {
                    Some(b'_') => k += 1,
                    Some(&c) => match char::from(c).to_digit(16) {
                        Some(d) => {
                            mantissa = mantissa.wrapping_mul(16).wrapping_add(u64::from(d));
                            k += 1;
                            true_off += 1;
                        }
                        None => break,
                    },
                    None => break,
                }
            }
            if mantissa >= MIN_16_DIGITS {
                exp = i64::try_from(int_end).ok()? - i64::try_from(true_off).ok()?;
            } else {
                // the next byte is the point: the fraction's digits, as many as keep the mantissa below 10^15
                k += 1;
                let marker = true_off;
                while mantissa < MIN_16_DIGITS {
                    match s.get(k) {
                        Some(b'_') => k += 1,
                        Some(&c) => match char::from(c).to_digit(16) {
                            Some(d) => {
                                mantissa = mantissa.wrapping_mul(16).wrapping_add(u64::from(d));
                                k += 1;
                                true_off += 1;
                            }
                            None => break,
                        },
                        None => break,
                    }
                }
                exp = i64::try_from(marker).ok()? - i64::try_from(true_off).ok()?;
            }
            exp *= 4;
            exp += exp_number;
        }
    }
    Some((mantissa, exp, many))
}

/// A binary float format: its mantissa bits (= its fractional bits), its exponent bits, its exponents' range.
struct Format {
    mant: u32,
    exp_bits: u32,
    min_exp: i64,
    max_exp: i64,
}

const F32: Format = Format { mant: 23, exp_bits: 8, min_exp: -126, max_exp: 127 };
const F64: Format = Format { mant: 52, exp_bits: 11, min_exp: -1022, max_exp: 1023 };

/// convert_hex.zig, line by line: the float's bits.
fn convert_hex(f: &Format, mut mantissa: u64, mut exp: i64, negative: bool, many: bool) -> u64 {
    let sign: u64 = if negative { 1 << (f.mant + f.exp_bits) } else { 0 };
    let bias = f.min_exp - 1;
    if mantissa == 0 {
        return sign;
    }
    exp += i64::from(f.mant);
    while mantissa != 0 && mantissa >> (f.mant + 2) == 0 {
        mantissa <<= 1;
        exp -= 1;
    }
    if many {
        mantissa |= 1;
    }
    while mantissa >> (1 + f.mant + 2) != 0 {
        mantissa = (mantissa >> 1) | (mantissa & 1);
        exp += 1;
    }
    while mantissa > 1 && exp < f.min_exp - 2 {
        mantissa = (mantissa >> 1) | (mantissa & 1);
        exp += 1;
    }
    let mut round = mantissa & 3;
    mantissa >>= 2;
    round |= mantissa & 1;
    exp += 2;
    if round == 3 {
        mantissa += 1;
        if mantissa == 1 << (1 + f.mant) {
            mantissa >>= 1;
            exp += 1;
        }
    }
    if mantissa >> f.mant == 0 {
        exp = bias;
    }
    let exp_mask: u64 = (1 << f.exp_bits) - 1;
    if exp > f.max_exp {
        // the infinity of the sign
        return sign | (exp_mask << f.mant);
    }
    let mut bits = mantissa & ((1 << f.mant) - 1);
    // (the exponent masked as an i64 first, as the Zig masks then casts: the result is never negative)
    let biased = (exp - bias) & ((1i64 << f.exp_bits) - 1);
    bits |= u64::try_from(biased).unwrap_or(0) << f.mant;
    bits | sign
}

/// A number of either float type: its sign, then a hexadecimal or a decimal form, else inf, infinity or nan.
enum Parsed {
    Decimal(String),
    Hex(u64, i64, bool, bool),
    Inf(bool),
    Nan,
}

fn parse_float(s: &[u8]) -> Result<Parsed, &'static str> {
    let Some(&first) = s.first() else { return Err(INVALID) };
    let negative = first == b'-';
    let rest = if first == b'-' || first == b'+' { &s[1..] } else { s };
    if rest.is_empty() {
        return Err(INVALID);
    }
    if rest.len() >= 2 && rest[0] == b'0' && rest[1].eq_ignore_ascii_case(&b'x') {
        if let Some((m, e, many)) = hexadecimal(&rest[2..]) {
            return Ok(Parsed::Hex(m, e, negative, many));
        }
    } else if let Some(t) = decimal(rest, negative) {
        return Ok(Parsed::Decimal(t));
    }
    let lower = rest.to_ascii_lowercase();
    if lower == b"inf" || lower == b"infinity" {
        return Ok(Parsed::Inf(negative));
    }
    if lower == b"nan" {
        return Ok(Parsed::Nan);
    }
    Err(INVALID)
}

/// parseFloat(f32, s).
pub fn parse_f32(s: &[u8]) -> Result<f32, &'static str> {
    Ok(match parse_float(s)? {
        Parsed::Decimal(t) => t.parse::<f32>().map_err(|_| INVALID)?,
        Parsed::Hex(m, e, neg, many) => f32::from_bits(u32::try_from(convert_hex(&F32, m, e, neg, many)).unwrap_or(0)),
        Parsed::Inf(neg) => {
            if neg {
                f32::NEG_INFINITY
            } else {
                f32::INFINITY
            }
        }
        Parsed::Nan => f32::NAN,
    })
}

/// parseFloat(f64, s).
pub fn parse_f64(s: &[u8]) -> Result<f64, &'static str> {
    Ok(match parse_float(s)? {
        Parsed::Decimal(t) => t.parse::<f64>().map_err(|_| INVALID)?,
        Parsed::Hex(m, e, neg, many) => f64::from_bits(convert_hex(&F64, m, e, neg, many)),
        Parsed::Inf(neg) => {
            if neg {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }
        }
        Parsed::Nan => f64::NAN,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_as_zig_reads_them() {
        let _serial = crate::ocr_error::serial();
        // lib/std/fmt.zig's own tests, base 10
        assert_eq!(parse_i64(b"-10"), Ok(-10));
        assert_eq!(parse_i64(b"+10"), Ok(10));
        assert_eq!(parse_usize(b"+10"), Ok(10));
        assert_eq!(parse_usize(b" 10"), Err(INVALID));
        assert_eq!(parse_usize(b"10 "), Err(INVALID));
        assert_eq!(parse_usize(b"_10_"), Err(INVALID));
        assert_eq!(parse_usize(b"1_0"), Ok(10));
        assert_eq!(parse_usize(b""), Err(INVALID));
        assert_eq!(parse_i64(b"+"), Err(INVALID));
        assert_eq!(parse_i64(b"-"), Err(INVALID));
        assert_eq!(parse_u8(b"255"), Ok(255));
        assert_eq!(parse_u8(b"256"), Err(OVERFLOW));
        assert_eq!(parse_u8(b"-0"), Ok(0));
        assert_eq!(parse_u8(b"-5"), Err(OVERFLOW));
        assert_eq!(parse_i64(b"-9223372036854775808"), Ok(i64::MIN));
        assert_eq!(parse_i64(b"9223372036854775808"), Err(OVERFLOW));
        // a step past the range before the bad character: Overflow, as Zig's loop meets it first
        assert_eq!(parse_u8(b"9999x"), Err(OVERFLOW));
        assert_eq!(parse_u8(b"9x99"), Err(INVALID));
        assert_eq!(parse_i64(b"0x10"), Err(INVALID));
    }

    #[test]
    fn floats_as_zig_reads_them() {
        let _serial = crate::ocr_error::serial();
        assert_eq!(parse_f32(b"1e-05"), Ok(1e-5));
        assert_eq!(parse_f32(b"-0.5"), Ok(-0.5));
        assert_eq!(parse_f32(b"1."), Ok(1.0));
        assert_eq!(parse_f32(b".5"), Ok(0.5));
        assert_eq!(parse_f32(b"1.e2"), Ok(100.0));
        assert_eq!(parse_f32(b"1_000.5"), Ok(1000.5));
        assert_eq!(parse_f32(b"1__0"), Err(INVALID));
        assert_eq!(parse_f32(b"1._5"), Err(INVALID));
        assert_eq!(parse_f32(b"1e1_0"), Ok(1e10));
        assert_eq!(parse_f32(b"1e1__0"), Err(INVALID));
        assert_eq!(parse_f32(b"."), Err(INVALID));
        assert_eq!(parse_f32(b"e5"), Err(INVALID));
        assert_eq!(parse_f32(b"1e"), Err(INVALID));
        assert_eq!(parse_f32(b"1e+"), Err(INVALID));
        assert_eq!(parse_f32(b"--1"), Err(INVALID));
        assert_eq!(parse_f32(b""), Err(INVALID));
        assert_eq!(parse_f32(b"-"), Err(INVALID));
        assert_eq!(parse_f32(b"INF"), Ok(f32::INFINITY));
        assert_eq!(parse_f32(b"-Infinity"), Ok(f32::NEG_INFINITY));
        assert_eq!(parse_f32(b"infx"), Err(INVALID));
        assert!(parse_f32(b"-nan").is_ok_and(|v| v.is_nan() && v.is_sign_positive()));
        assert_eq!(parse_f32(b"1e40"), Ok(f32::INFINITY));
        assert_eq!(parse_f32(b"3.4028235e38"), Ok(f32::MAX));
        // lib/std/fmt/parse_float.zig's hexadecimal tests, for f32
        assert_eq!(parse_f32(b"0x1p0"), Ok(1.0));
        assert_eq!(parse_f32(b"-0x1p-1"), Ok(-0.5));
        assert_eq!(parse_f32(b"0x10p+10"), Ok(16384.0));
        assert_eq!(parse_f32(b"0x10p-10"), Ok(0.015625));
        assert_eq!(parse_f32(b"0x0.ffffffp128"), Ok(f32::MAX));
        // 0x1234570 * 2^-153 = 0x123457 * 2^-149: a subnormal, exactly
        assert_eq!(parse_f32(b"0x0.1234570p-125"), Ok(f32::from_bits(0x0012_3457)));
        assert_eq!(parse_f32(b"0x1.fffffeP+127"), Ok(f32::MAX));
        assert_eq!(parse_f32(b"-0x1.fffffeP+127"), Ok(-f32::MAX));
        assert_eq!(parse_f32(b"0x1p-126"), Ok(f32::MIN_POSITIVE));
        assert_eq!(parse_f32(b"0x1P-149"), Ok(f32::from_bits(1)));
        assert_eq!(parse_f32(b"0x9999p9999"), Ok(f32::INFINITY));
        assert_eq!(parse_f32(b"-0x9999p9999"), Ok(f32::NEG_INFINITY));
        assert_eq!(parse_f32(b"0x0"), Ok(0.0));
        assert_eq!(parse_f32(b"-0x0.00000p42"), Ok(0.0));
        // twenty digits, past the sixteen the mantissa holds: 2^64 - 1 rounds to 2^64 (Zig's test against f128)
        assert_eq!(parse_f32(b"0xffffffffffffffff.0p0"), Ok(18_446_744_073_709_551_616.0));
        assert_eq!(parse_f32(b"0x1_0.8"), Ok(16.5));
        assert_eq!(parse_f32(b"0x"), Err(INVALID));
    }

    #[test]
    fn doubles_as_zig_reads_them() {
        let _serial = crate::ocr_error::serial();
        // lib/std/fmt/parse_float.zig's f64 tests
        assert_eq!(parse_f64(b"1.7976931348623157E308"), Ok(f64::MAX));
        assert_eq!(parse_f64(b"0x1p0"), Ok(1.0));
        assert_eq!(parse_f64(b"-0x1p-1"), Ok(-0.5));
        assert_eq!(parse_f64(b"0x10p+10"), Ok(16384.0));
        assert_eq!(parse_f64(b"0x10p-10"), Ok(0.015625));
        assert_eq!(parse_f64(b"0x1.fffffffffffffp+1023"), Ok(f64::MAX));
        assert_eq!(parse_f64(b"-0x1.fffffffffffffp1023"), Ok(-f64::MAX));
        assert_eq!(parse_f64(b"0x1p-1022"), Ok(f64::MIN_POSITIVE));
        assert_eq!(parse_f64(b"0x1p-1074"), Ok(f64::from_bits(1)));
        assert_eq!(parse_f64(b"0x1p1024"), Ok(f64::INFINITY));
        assert!(parse_f64(b"-0x0").is_ok_and(|v| v == 0.0 && v.is_sign_negative()));
        // the decimal grammar is the f32 one, rounded to the double
        assert_eq!(parse_f64(b"0.1"), Ok(0.1));
        assert_eq!(parse_f64(b"1_0.2_5"), Ok(10.25));
        assert_eq!(parse_f64(b"1e1__0"), Err(INVALID));
        assert_eq!(parse_f64(b"-INFINITY"), Ok(f64::NEG_INFINITY));
        assert!(parse_f64(b"nan").is_ok_and(f64::is_nan));
        assert_eq!(parse_f64(b"4 "), Err(INVALID));
        assert_eq!(parse_f64(b""), Err(INVALID));
    }
}
