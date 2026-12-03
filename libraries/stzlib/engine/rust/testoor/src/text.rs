//! The text rules the judge shares, ported from `engine/src/testoor_text.zig` at stzlib 9f08c4dec: the parts the units
//! ported so far call. Each is a port of a Ring behaviour the Zig measured and pinned.

/// An output buffer that knows the escape Ring's `_TourJsonStr` writes: FIVE escapes only (backslash, quote, TAB, LF,
/// CR). Every other byte, control bytes and non-ASCII alike, goes through raw.
#[derive(Default)]
pub struct Buf {
    out: Vec<u8>,
}

impl Buf {
    pub fn new() -> Buf {
        Buf { out: Vec::new() }
    }

    pub fn s(&mut self, s: &[u8]) {
        self.out.extend_from_slice(s);
    }

    pub fn c(&mut self, ch: u8) {
        self.out.push(ch);
    }

    pub fn int(&mut self, n: i64) {
        self.s(n.to_string().as_bytes());
    }

    /// a number as Ring prints it (fmt_num)
    pub fn num(&mut self, v: f64) {
        self.s(fmt_num(v).as_bytes());
    }

    pub fn len(&self) -> usize {
        self.out.len()
    }

    pub fn is_empty(&self) -> bool {
        self.out.is_empty()
    }

    pub fn bytes(&self) -> &[u8] {
        &self.out
    }

    /// a JSON string: quotes and the five escapes
    pub fn js(&mut self, s: &[u8]) {
        self.c(b'"');
        for &ch in s {
            match ch {
                b'\\' => self.s(b"\\\\"),
                b'"' => self.s(b"\\\""),
                b'\t' => self.s(b"\\t"),
                b'\n' => self.s(b"\\n"),
                b'\r' => self.s(b"\\r"),
                _ => self.c(ch),
            }
        }
        self.c(b'"');
    }

    pub fn done(self) -> Vec<u8> {
        self.out
    }
}

/// Ring's `trim`: the byte 32 at both ends, nothing else.
pub fn trim_sp(s: &[u8]) -> &[u8] {
    let mut a = 0;
    let mut b = s.len();
    while a < b && s[a] == b' ' {
        a += 1;
    }
    while b > a && s[b - 1] == b' ' {
        b -= 1;
    }
    &s[a..b]
}

/// Zig's `std.fmt.parseInt` for an unsigned result no larger than `max`: an optional + or -, then digits of `base`
/// with `_` allowed anywhere but first and last; a minus is taken when every digit is 0. None where Zig answers an
/// error.
pub fn zig_parse_uint(buf: &[u8], base: u32, max: u64) -> Option<u64> {
    let (neg, body) = match buf.first() {
        None => return None,
        Some(b'+') => (false, &buf[1..]),
        Some(b'-') => (true, &buf[1..]),
        Some(_) => (false, buf),
    };
    if body.is_empty() || body[0] == b'_' || body[body.len() - 1] == b'_' {
        return None;
    }
    let mut acc: u64 = 0;
    for &c in body {
        if c == b'_' {
            continue;
        }
        let d = u64::from(char::from(c).to_digit(base)?);
        if neg {
            // only 0 can be negated into an unsigned
            if d != 0 || acc != 0 {
                return None;
            }
            continue;
        }
        acc = acc.checked_mul(u64::from(base))?.checked_add(d)?;
        if acc > max {
            return None;
        }
    }
    Some(acc)
}

/// The number a Ring numeric string means, or None where Ring raises R41. Ring takes leading spaces, a sign,
/// decimals, an exponent and 0x hex; an empty string is 0.
pub fn parse_number(s: &[u8]) -> Option<f64> {
    let t = trim_sp(s);
    if t.is_empty() {
        return Some(0.0);
    }
    let mut body = t;
    let mut neg = false;
    if body[0] == b'-' || body[0] == b'+' {
        neg = body[0] == b'-';
        body = &body[1..];
    }
    if body.is_empty() {
        return None;
    }
    let v = if body.len() > 2 && body[0] == b'0' && (body[1] == b'x' || body[1] == b'X') {
        let n = zig_parse_uint(&body[2..], 16, u64::MAX)?;
        // the nearest double, as Zig's @floatFromInt
        n as f64
    } else {
        if !body.iter().all(|&c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-')) {
            return None;
        }
        std::str::from_utf8(body).ok()?.parse::<f64>().ok()?
    };
    Some(if neg { -v } else { v })
}

/// How Zig's `{d}` writes an f64: the shortest decimal that reads back to it, with no exponent; nan, -nan, inf, -inf.
pub fn fmt_f64(v: f64) -> String {
    if v.is_nan() {
        return String::from(if v.is_sign_negative() { "-nan" } else { "nan" });
    }
    if v.is_infinite() {
        return String::from(if v < 0.0 { "-inf" } else { "inf" });
    }
    format!("{v}")
}

/// Zig's `std.fmt.parseInt(i64, s, 10)`: an optional + or -, then decimal digits with `_` allowed anywhere but first
/// and last; None where Zig answers an error, an overflow included.
pub fn zig_parse_i64(buf: &[u8]) -> Option<i64> {
    let (neg, body) = match buf.first() {
        None => return None,
        Some(b'+') => (false, &buf[1..]),
        Some(b'-') => (true, &buf[1..]),
        Some(_) => (false, buf),
    };
    if body.is_empty() || body[0] == b'_' || body[body.len() - 1] == b'_' {
        return None;
    }
    let mut acc: i64 = 0;
    for &c in body {
        if c == b'_' {
            continue;
        }
        let d = i64::from(char::from(c).to_digit(10)?);
        acc = acc.checked_mul(10)?;
        // a negative number is accumulated below zero, so i64's least value is read
        acc = if neg { acc.checked_sub(d)? } else { acc.checked_add(d)? };
    }
    Some(acc)
}

/// How Ring prints a number (testoor_text.zig fmtNum): a whole value below 9e18 in magnitude without decimals, every
/// other value with two, rounded on the EXACT binary value, ties to even; nan, inf and -inf by name.
///
/// The Zig's arithmetic is kept as it is, its one bound included: a whole value is shifted by at most 2^60, so a value
/// of 2^113 or more prints as its mantissa times 2^60, not as itself (a finding for the owner, TESTOOR-FMTNUMBIG-01).
pub fn fmt_num(v: f64) -> String {
    if v.is_nan() {
        return String::from("nan");
    }
    if v.is_infinite() {
        return String::from(if v < 0.0 { "-inf" } else { "inf" });
    }
    if v == v.floor() && v.abs() < 9.0e18 {
        if let Some(n) = stz_seam::exact_i64(v) {
            return n.to_string();
        }
    }
    let neg = v < 0.0;
    let bits = v.abs().to_bits();
    let e_raw = i32::try_from((bits >> 52) & 0x7ff).unwrap_or(0);
    let mant = bits & ((1u64 << 52) - 1);
    let (m, e): (u128, i32) =
        if e_raw == 0 { (u128::from(mant), -1074) } else { (u128::from(mant | (1u64 << 52)), e_raw - 1075) };
    let mut q: u128 = 0;
    if e >= 0 {
        // a whole value of 9e18 or more: m < 2^53 and the shift at most 60, so q stays below 2^120
        q = (m << e.min(60).unsigned_abs()) * 100;
    } else if -e < 120 {
        let sh = e.unsigned_abs();
        let num = m * 100;
        q = num >> sh;
        let rem = num & ((1u128 << sh) - 1);
        let half = 1u128 << (sh - 1);
        if rem > half || (rem == half && (q & 1) == 1) {
            q += 1;
        }
    }
    format!("{}{}.{:02}", if neg { "-" } else { "" }, q / 100, q % 100)
}
