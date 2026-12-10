//! Number reading as the Zig's standard library reads it, for the OBJ loader of gpu_mesh.rs: `std.fmt.parseInt(i64, s,
//! 10)` and `std.fmt.parseFloat(f32, s)` of Zig 0.15.2 (lib/std/fmt.zig and lib/std/fmt/parse_float/), so a text the
//! Zig loader takes is taken here and one it refuses is refused.
//!
//! The grammar is the Zig's, followed step by step: an optional sign; digits with `_` between them (never at either
//! end, and for a float never beside anything but a digit); for a float, an optional fraction, an optional exponent
//! (`e` or `E`, or `p` / `P` after `0x`), a hexadecimal form after `0x` or `0X`, and `inf`, `infinity` and `nan` in any
//! case. The VALUE of a decimal is the correctly rounded f32 of its digits, which is what the Zig's algorithms (a port
//! of the same Eisel-Lemire and slow-path ones as Rust's) give; a hexadecimal is converted by a port of the Zig's
//! convert_hex.zig, mantissa bits and rounding as it does them.

/// `std.fmt.parseInt(i64, s, 10)`: None where the Zig answers an error (InvalidCharacter, Overflow).
pub fn parse_i64(s: &[u8]) -> Option<i64> {
    let (neg, digits) = match s.first() {
        None => return None,
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        Some(_) => (false, s),
    };
    if digits.is_empty() || digits[0] == b'_' || digits[digits.len() - 1] == b'_' {
        return None;
    }
    let mut acc: i64 = 0;
    for &c in digits {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = i64::from(c - b'0');
        acc = acc.checked_mul(10)?;
        acc = if neg { acc.checked_sub(d)? } else { acc.checked_add(d)? };
    }
    Some(acc)
}

/// The digits of a float being read: the Zig's FloatStream.
struct Stream<'a> {
    s: &'a [u8],
    offset: usize,
    underscores: usize,
}

impl Stream<'_> {
    fn first(&self) -> Option<u8> {
        self.s.get(self.offset).copied()
    }
    /// The offset counting no underscore (`offsetTrue`).
    fn true_offset(&self) -> usize {
        self.offset - self.underscores
    }
    fn reset(&mut self) {
        self.offset = 0;
        self.underscores = 0;
    }
    /// The next digit of the base, skipping underscores (`scanDigit`).
    fn scan_digit(&mut self, base: u8) -> Option<u8> {
        loop {
            let c = self.first()?;
            if c.is_ascii_digit() {
                self.offset += 1;
                return Some(c - b'0');
            } else if base == 16 && (b'a'..=b'f').contains(&c) {
                self.offset += 1;
                return Some(c - b'a' + 10);
            } else if base == 16 && (b'A'..=b'F').contains(&c) {
                self.offset += 1;
                return Some(c - b'A' + 10);
            } else if c == b'_' {
                self.offset += 1;
                self.underscores += 1;
            } else {
                return None;
            }
        }
    }
}

fn is_digit(c: u8, base: u8) -> bool {
    c.is_ascii_digit() || (base == 16 && c.is_ascii_hexdigit())
}

/// `validUnderscores`: each underscore stands between two digits of the base.
fn valid_underscores(s: &[u8], base: u8) -> bool {
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'_' {
            if i == 0 || i + 1 == s.len() {
                return false;
            }
            if !is_digit(s[i - 1], base) || !is_digit(s[i + 1], base) {
                return false;
            }
            i += 1;
        }
        i += 1;
    }
    true
}

/// `tryParseDigits`, wrapping as the Zig's does.
fn digits(st: &mut Stream, x: &mut u64, base: u8) {
    while let Some(d) = st.scan_digit(base) {
        *x = x.wrapping_mul(u64::from(base)).wrapping_add(u64::from(d));
    }
}

fn min_n_digit_int(n: usize) -> u64 {
    let mut v: u64 = 1;
    for _ in 1..n {
        v = v.wrapping_mul(10);
    }
    v
}

/// `tryParseNDigits` (the Zig compares with the DECIMAL n-digit minimum whatever the base, and so does this).
fn n_digits(st: &mut Stream, x: &mut u64, base: u8, n: usize) {
    while *x < min_n_digit_int(n) {
        match st.scan_digit(base) {
            Some(d) => *x = x.wrapping_mul(u64::from(base)).wrapping_add(u64::from(d)),
            None => break,
        }
    }
}

/// `parseScientific`: the exponent's digits, saturating.
fn scientific(st: &mut Stream) -> Option<i64> {
    let mut negative = false;
    if let Some(c) = st.first() {
        negative = c == b'-';
        if c == b'-' || c == b'+' {
            st.offset += 1;
        }
    }
    if st.first().is_some_and(|c| c.is_ascii_digit()) {
        let mut e: i64 = 0;
        while let Some(d) = st.scan_digit(10) {
            if e < 0x1000_0000 {
                e = 10 * e + i64::from(d);
            }
        }
        return Some(if negative { -e } else { e });
    }
    None
}

struct Number {
    exponent: i64,
    mantissa: u64,
    negative: bool,
    many_digits: bool,
}

/// `parsePartialNumberBase`: the number and how many bytes it took, or None.
fn partial(s: &[u8], negative: bool, base: u8) -> Option<(Number, usize)> {
    let (max_digits, exp_char) = if base == 16 { (16usize, b'p') } else { (19usize, b'e') };
    let mut st = Stream { s, offset: 0, underscores: 0 };
    let mut mantissa: u64 = 0;
    digits(&mut st, &mut mantissa, base);
    let int_end = st.true_offset();
    let mut n_digits_seen = i64::try_from(st.true_offset()).ok()?;

    let mut exponent: i64 = 0;
    if st.first() == Some(b'.') {
        st.offset += 1;
        let marker = st.true_offset();
        digits(&mut st, &mut mantissa, base);
        let after = i64::try_from(st.true_offset() - marker).ok()?;
        exponent = -after;
        n_digits_seen += after;
    }
    if base == 16 {
        exponent *= 4;
    }
    if n_digits_seen == 0 {
        return None;
    }

    let mut exp_number: i64 = 0;
    if st.first().map(|c| c.to_ascii_lowercase()) == Some(exp_char) {
        st.offset += 1;
        exp_number = scientific(&mut st)?;
        exponent += exp_number;
    }
    let len = st.offset;
    if st.underscores > 0 && !valid_underscores(s, base) {
        return None;
    }
    let max = i64::try_from(max_digits).ok()?;
    if n_digits_seen <= max {
        return Some((Number { exponent, mantissa, negative, many_digits: false }, len));
    }

    n_digits_seen -= max;
    let mut many_digits = false;
    st.reset();
    while let Some(c) = st.first().filter(|c| *c == b'0' || *c == b'.' || *c == b'_') {
        if c != b'_' {
            n_digits_seen -= i64::from(c.saturating_sub(b'0' - 1));
        } else {
            st.underscores += 1;
        }
        st.offset += 1;
    }
    if n_digits_seen > 0 {
        many_digits = true;
        mantissa = 0;
        st.reset();
        n_digits(&mut st, &mut mantissa, base, max_digits);
        exponent = if mantissa >= min_n_digit_int(max_digits) {
            i64::try_from(int_end).ok()? - i64::try_from(st.true_offset()).ok()?
        } else {
            st.offset += 1;
            let marker = st.true_offset();
            n_digits(&mut st, &mut mantissa, base, max_digits);
            i64::try_from(marker).ok()? - i64::try_from(st.true_offset()).ok()?
        };
        if base == 16 {
            exponent *= 4;
        }
        exponent += exp_number;
    }
    Some((Number { exponent, mantissa, negative, many_digits }, len))
}

/// convert_hex.zig for f32: the mantissa normalised with a sticky bit, rounded to nearest even.
fn convert_hex(mut n: Number) -> f32 {
    const MAX_EXP: i64 = 127;
    const MIN_EXP: i64 = -126;
    const MANTISSA_BITS: u32 = 23;
    const FRACTIONAL_BITS: u32 = 23;
    const EXP_BITS: u32 = 8;
    let exp_bias = MIN_EXP - 1;
    if n.mantissa == 0 {
        return if n.negative { -0.0 } else { 0.0 };
    }
    n.exponent += i64::from(FRACTIONAL_BITS);
    while n.mantissa != 0 && n.mantissa >> (MANTISSA_BITS + 2) == 0 {
        n.mantissa <<= 1;
        n.exponent -= 1;
    }
    if n.many_digits {
        n.mantissa |= 1;
    }
    while n.mantissa >> (1 + FRACTIONAL_BITS + 2) != 0 {
        n.mantissa = (n.mantissa >> 1) | (n.mantissa & 1);
        n.exponent += 1;
    }
    while n.mantissa > 1 && n.exponent < MIN_EXP - 2 {
        n.mantissa = (n.mantissa >> 1) | (n.mantissa & 1);
        n.exponent += 1;
    }
    let mut round = n.mantissa & 3;
    n.mantissa >>= 2;
    round |= n.mantissa & 1;
    n.exponent += 2;
    if round == 3 {
        n.mantissa += 1;
        if n.mantissa == 1 << (1 + FRACTIONAL_BITS) {
            n.mantissa >>= 1;
            n.exponent += 1;
        }
    }
    if n.mantissa >> FRACTIONAL_BITS == 0 {
        n.exponent = exp_bias;
    }
    if n.exponent > MAX_EXP {
        return if n.negative { f32::NEG_INFINITY } else { f32::INFINITY };
    }
    let mut bits = n.mantissa & ((1 << MANTISSA_BITS) - 1);
    let e = u64::try_from((n.exponent - exp_bias) & ((1 << EXP_BITS) - 1)).unwrap_or(0);
    bits |= e << MANTISSA_BITS;
    if n.negative {
        bits |= 1 << (MANTISSA_BITS + EXP_BITS);
    }
    f32::from_bits(u32::try_from(bits).unwrap_or(0))
}

/// The correctly rounded f32 of a decimal the grammar took: its digits and exponent, written out without underscores.
fn convert_decimal(body: &[u8], negative: bool) -> Option<f32> {
    let mut text = String::with_capacity(body.len() + 1);
    if negative {
        text.push('-');
    }
    for &c in body {
        if c != b'_' {
            text.push(char::from(c));
        }
    }
    text.parse::<f32>().ok()
}

/// `std.fmt.parseFloat(f32, s)`: None where the Zig answers InvalidCharacter.
pub fn parse_f32(s: &[u8]) -> Option<f32> {
    if s.is_empty() {
        return None;
    }
    let negative = s[0] == b'-';
    let body = if s[0] == b'-' || s[0] == b'+' { &s[1..] } else { s };
    if body.is_empty() {
        return None;
    }
    let hex = body.len() >= 2 && body[0] == b'0' && body[1].to_ascii_lowercase() == b'x';
    let number = if hex {
        partial(&body[2..], negative, 16).filter(|(_, used)| used + 2 == body.len()).map(|(n, _)| n)
    } else {
        partial(body, negative, 10).filter(|(_, used)| *used == body.len()).map(|(n, _)| n)
    };
    match number {
        Some(n) if hex => Some(convert_hex(n)),
        Some(_) => convert_decimal(body, negative),
        None => inf_or_nan(body, negative),
    }
}

/// `parseInfOrNan`: inf, infinity or nan, in any case, and nothing after it.
fn inf_or_nan(s: &[u8], negative: bool) -> Option<f32> {
    let lower: Vec<u8> = s.iter().map(u8::to_ascii_lowercase).collect();
    if lower == b"inf" || lower == b"infinity" {
        return Some(if negative { f32::NEG_INFINITY } else { f32::INFINITY });
    }
    if lower == b"nan" {
        return Some(f32::NAN);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_as_zig_reads_them() {
        assert_eq!(parse_i64(b"-10"), Some(-10));
        assert_eq!(parse_i64(b"+10"), Some(10));
        assert_eq!(parse_i64(b"1_000"), Some(1000));
        assert_eq!(parse_i64(b"1__0"), Some(10));
        assert_eq!(parse_i64(b"_10"), None);
        assert_eq!(parse_i64(b"10_"), None);
        assert_eq!(parse_i64(b" 10"), None);
        assert_eq!(parse_i64(b"+"), None);
        assert_eq!(parse_i64(b""), None);
        assert_eq!(parse_i64(b"-9223372036854775808"), Some(i64::MIN));
        assert_eq!(parse_i64(b"9223372036854775808"), None);
    }

    #[test]
    fn floats_as_zig_reads_them() {
        assert_eq!(parse_f32(b"1.5"), Some(1.5));
        assert_eq!(parse_f32(b"-0.25"), Some(-0.25));
        assert_eq!(parse_f32(b"1e3"), Some(1000.0));
        assert_eq!(parse_f32(b"1E-1"), Some(0.1));
        assert_eq!(parse_f32(b"1_0.5"), Some(10.5));
        assert_eq!(parse_f32(b"1_.5"), None);
        assert_eq!(parse_f32(b"."), None);
        assert_eq!(parse_f32(b"1."), Some(1.0));
        assert_eq!(parse_f32(b".5"), Some(0.5));
        assert_eq!(parse_f32(b"1e"), None);
        assert_eq!(parse_f32(b"0x1p3"), Some(8.0));
        assert_eq!(parse_f32(b"0x1.8p1"), Some(3.0));
        assert_eq!(parse_f32(b"INF"), Some(f32::INFINITY));
        assert_eq!(parse_f32(b"-Infinity"), Some(f32::NEG_INFINITY));
        assert!(parse_f32(b"nan").is_some_and(f32::is_nan));
        assert_eq!(parse_f32(b"infx"), None);
        assert_eq!(parse_f32(b"1.5x"), None);
        assert_eq!(parse_f32(b"0.1000000000000000000000001"), Some(0.1));
    }
}
