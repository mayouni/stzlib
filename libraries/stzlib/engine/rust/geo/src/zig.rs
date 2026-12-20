//! What the geo group needs of Zig's own semantics, written out so the Rust answers what the Zig answers: Zig's
//! `@mod`, `math.clamp`, `math.sign` and `@intFromFloat` on floats, the `std.Random.DefaultPrng` (Xoshiro256++ seeded
//! through SplitMix64) with its `float(f64)`, and `std.fmt.parseFloat` / `parseInt` as readAsciiGrid uses them (Zig
//! 0.15.2, the version the engine is built with).
//!
//! `@intFromFloat` stops the host in ReleaseSafe when the float's integer part does not fit the target type; here
//! the same case panics, and stz_seam turns the panic into a refusal.
use stz_zmath::ZigMath;

/// Zig's `@mod` on two floats, as its LLVM backend lowers it: `fmod(a, b)`, and for a negative `a`
/// `fmod(fmod(a, b) + b, b)`. Not `rem_euclid`: a tiny negative `a` gives 0 here where rem_euclid gives `b`.
pub fn fmod_zig(a: f64, b: f64) -> f64 {
    let r = a % b;
    if a < 0.0 { (r + b) % b } else { r }
}

/// `std.math.clamp(x, lo, hi)`, which is `@max(lo, @min(x, hi))`: a NaN `x` gives `hi`, as Zig's @min and @max return
/// the operand that is not NaN (Rust's f64::clamp would answer NaN).
pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    lo.max(x.min(hi))
}

/// `std.math.sign` on a float: 1, -1, or 0 for zero and NaN.
pub fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        0.0
    }
}

/// `@floatFromInt` of a size: the nearest double.
pub fn ff(n: usize) -> f64 {
    // @floatFromInt: the nearest double, as Rust's `as` rounds an integer to a float
    n as f64
}

/// `@floatFromInt` of a signed integer: the nearest double.
pub fn ffi(n: i64) -> f64 {
    // @floatFromInt: the nearest double, as Rust's `as` rounds an integer to a float
    n as f64
}

/// `@intFromFloat` into usize: the value truncated toward zero; a NaN, an infinity or an integer part outside
/// [0, 2^64) stops the host in Zig and panics here.
pub fn usize_from(x: f64) -> usize {
    let t = x.trunc();
    assert!((0.0..18_446_744_073_709_551_616.0).contains(&t), "@intFromFloat: {x} does not fit a usize");
    // exact: t is a whole number inside u64's range, checked above
    let u = t as u64;
    usize::try_from(u).expect("a u64 fits this machine's usize")
}

/// `@intFromFloat` into i64, the same way.
pub fn i64_from(x: f64) -> i64 {
    let t = x.trunc();
    assert!(
        (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&t),
        "@intFromFloat: {x} does not fit an i64"
    );
    // exact: t is a whole number inside i64's range, checked above
    t as i64
}

/// `@intFromFloat` into i32, the same way.
pub fn i32_from(x: f64) -> i32 {
    let t = x.trunc();
    assert!((-2_147_483_648.0..=2_147_483_647.0).contains(&t), "@intFromFloat: {x} does not fit an i32");
    // exact: t is a whole number inside i32's range, checked above
    t as i32
}

// ---- std.Random.DefaultPrng ---------------------------------------------------------------------------------------

/// Zig's std.Random.SplitMix64, which seeds Xoshiro256.
struct SplitMix64 {
    s: u64,
}

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.s = self.s.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// Zig's std.Random.Xoshiro256 (Xoshiro256++), the DefaultPrng.
pub struct Prng {
    s: [u64; 4],
}

impl Prng {
    /// `std.Random.DefaultPrng.init(seed)`
    pub fn init(seed: u64) -> Prng {
        let mut g = SplitMix64 { s: seed };
        Prng { s: [g.next(), g.next(), g.next(), g.next()] }
    }

    fn next(&mut self) -> u64 {
        let r = self.s[0].wrapping_add(self.s[3]).rotate_left(23).wrapping_add(self.s[0]);
        let t = self.s[1] << 17;
        self.s[2] ^= self.s[0];
        self.s[3] ^= self.s[1];
        self.s[1] ^= self.s[2];
        self.s[0] ^= self.s[3];
        self.s[2] ^= t;
        self.s[3] = self.s[3].rotate_left(45);
        r
    }

    /// `Random.float(f64)`: 52 random bits for the mantissa and the leading zeros of the rest for the exponent, as
    /// Zig 0.15.2 writes it. `r.int(u64)` fills eight bytes from one `next()` in little-endian order, which is that
    /// `next()` itself.
    pub fn float(&mut self) -> f64 {
        let rand = self.next();
        let mut rand_lz = u64::from(rand.leading_zeros());
        if rand_lz >= 12 {
            rand_lz = 12;
            loop {
                let addl = u64::from(self.next().leading_zeros());
                rand_lz += addl;
                if addl != 64 {
                    break;
                }
                if rand_lz >= 1022 {
                    rand_lz = 1022;
                    break;
                }
            }
        }
        let mantissa = rand & 0x000F_FFFF_FFFF_FFFF;
        let exponent = (1022 - rand_lz) << 52;
        f64::from_bits(exponent | mantissa)
    }
}

// ---- std.fmt.parseInt(usize, _, 10) -------------------------------------------------------------------------------

/// `std.fmt.parseInt(usize, s, 10)`: an optional `+` or `-` (a `-` takes only zero), decimal digits, and underscores
/// anywhere but first and last. None for what Zig refuses (InvalidCharacter, Overflow).
pub fn parse_usize(s: &[u8]) -> Option<usize> {
    let (neg, body) = match s.first() {
        None => return None,
        Some(b'+') => (false, &s[1..]),
        Some(b'-') => (true, &s[1..]),
        Some(_) => (false, s),
    };
    if body.is_empty() || body[0] == b'_' || body[body.len() - 1] == b'_' {
        return None;
    }
    let mut acc: u64 = 0;
    for &c in body {
        if c == b'_' {
            continue;
        }
        if !c.is_ascii_digit() {
            return None;
        }
        let d = u64::from(c - b'0');
        if acc != 0 {
            acc = acc.checked_mul(10)?;
        }
        // Zig adds a negative number's digits by subtracting them: any digit but 0 overflows an unsigned type
        if neg {
            acc = acc.checked_sub(d)?;
        } else {
            acc = acc.checked_add(d)?;
        }
    }
    usize::try_from(acc).ok()
}

// ---- std.fmt.parseFloat(f64, _) -----------------------------------------------------------------------------------

fn is_digit(c: u8, base: u32) -> bool {
    if base == 16 { c.is_ascii_hexdigit() } else { c.is_ascii_digit() }
}

/// Zig's `validUnderscores`: an underscore stands between two digits of the base, never twice in a row.
fn valid_underscores(s: &[u8], base: u32) -> bool {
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

/// The shape Zig's `parsePartialNumberBase` reads: digits (underscores skipped), an optional point and digits, an
/// optional exponent (`e` or `p`, a sign, decimal digits). Answers the digits before and after the point, the
/// exponent and how many bytes were read; None when no digit came before the exponent, or the exponent has none.
struct Shape {
    int_digits: Vec<u8>,
    frac_digits: Vec<u8>,
    exp: i64,
    used: usize,
    underscores: bool,
}

fn read_shape(s: &[u8], base: u32) -> Option<Shape> {
    let mut i = 0;
    let mut underscores = false;
    let mut int_digits = Vec::new();
    while i < s.len() && (is_digit(s[i], base) || s[i] == b'_') {
        if s[i] == b'_' {
            underscores = true;
        } else {
            int_digits.push(s[i]);
        }
        i += 1;
    }
    let mut frac_digits = Vec::new();
    if i < s.len() && s[i] == b'.' {
        i += 1;
        while i < s.len() && (is_digit(s[i], base) || s[i] == b'_') {
            if s[i] == b'_' {
                underscores = true;
            } else {
                frac_digits.push(s[i]);
            }
            i += 1;
        }
    }
    if int_digits.is_empty() && frac_digits.is_empty() {
        return None;
    }
    let exp_char = if base == 16 { b'p' } else { b'e' };
    let mut exp: i64 = 0;
    if i < s.len() && (s[i] | 0x20) == exp_char {
        i += 1;
        let mut negative = false;
        if i < s.len() && (s[i] == b'-' || s[i] == b'+') {
            negative = s[i] == b'-';
            i += 1;
        }
        if !(i < s.len() && s[i].is_ascii_digit()) {
            return None;
        }
        while i < s.len() && (s[i].is_ascii_digit() || s[i] == b'_') {
            if s[i] == b'_' {
                underscores = true;
            } else if exp < 0x1000_0000 {
                exp = 10 * exp + i64::from(s[i] - b'0');
            }
            i += 1;
        }
        if negative {
            exp = -exp;
        }
    }
    Some(Shape { int_digits, frac_digits, exp, used: i, underscores })
}

/// `std.fmt.parseFloat(f64, s)`: a sign, then a decimal number, a hexadecimal one (`0x`, exponent `p`), or `inf`,
/// `infinity`, `nan` in any case; underscores between digits. None for what Zig refuses. A decimal is rounded
/// correctly, as Zig's is (Rust's own reader does the rounding); a hexadecimal is converted as Zig's convertHex does.
pub fn parse_float(s: &[u8]) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    let negative = s[0] == b'-';
    let body = if s[0] == b'-' || s[0] == b'+' { &s[1..] } else { s };
    if body.is_empty() {
        return None;
    }
    let hex = body.len() >= 2 && body[0] == b'0' && (body[1] | 0x20) == b'x';
    let digits = if hex { &body[2..] } else { body };
    let base = if hex { 16 } else { 10 };
    if let Some(sh) = read_shape(digits, base)
        && sh.used == digits.len()
        && (!sh.underscores || valid_underscores(digits, base))
    {
        return Some(if hex { hex_value(&sh, negative) } else { decimal_value(&sh, negative) });
    }
    if hex {
        return None;
    }
    inf_or_nan(body, negative)
}

fn inf_or_nan(s: &[u8], negative: bool) -> Option<f64> {
    let lower: Vec<u8> = s.iter().map(u8::to_ascii_lowercase).collect();
    if lower == b"inf" || lower == b"infinity" {
        return Some(if negative { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    if lower == b"nan" {
        return Some(f64::NAN);
    }
    None
}

fn decimal_value(sh: &Shape, negative: bool) -> f64 {
    // the digits again, in the form Rust's reader takes: the same number, so the same correctly rounded double
    let mut t = String::new();
    if negative {
        t.push('-');
    }
    if sh.int_digits.is_empty() {
        t.push('0');
    }
    t.extend(sh.int_digits.iter().map(|&c| char::from(c)));
    if !sh.frac_digits.is_empty() {
        t.push('.');
        t.extend(sh.frac_digits.iter().map(|&c| char::from(c)));
    }
    t.push('e');
    t.push_str(&sh.exp.to_string());
    t.parse::<f64>().unwrap_or(f64::NAN)
}

fn hex_digit(c: u8) -> u64 {
    match c {
        b'0'..=b'9' => u64::from(c - b'0'),
        _ => u64::from((c | 0x20) - b'a' + 10),
    }
}

/// Zig's parsePartialNumberBase in base 16 and convertHex: sixteen hexadecimal digits of mantissa at most, and when
/// there are more significant ones, the first sixteen and a sticky bit.
fn hex_value(sh: &Shape, negative: bool) -> f64 {
    let all: Vec<u8> = sh.int_digits.iter().chain(sh.frac_digits.iter()).copied().collect();
    let n_after_dot = i64::try_from(sh.frac_digits.len()).unwrap_or(i64::MAX / 8);
    let mut mantissa: u64 = 0;
    for &c in &all {
        mantissa = mantissa.wrapping_mul(16).wrapping_add(hex_digit(c));
    }
    let mut exponent: i64 = -n_after_dot * 4 + sh.exp;
    let mut many_digits = false;
    // the significant digits past the sixteenth: leading zeros (and the point) do not count
    let first_nonzero = all.iter().position(|&c| c != b'0');
    if all.len() > 16 && first_nonzero.is_some_and(|f| all.len() - f > 16) {
        many_digits = true;
        // Zig re-reads from the start while the mantissa is below min_n_digit_int(u64, 16), which multiplies by TEN
        // whatever the base: 10^15, so about thirteen hexadecimal digits are kept, not sixteen
        const ENOUGH: u64 = 1_000_000_000_000_000;
        mantissa = 0;
        let mut int_taken = 0usize;
        for &c in &sh.int_digits {
            if mantissa >= ENOUGH {
                break;
            }
            mantissa = mantissa * 16 + hex_digit(c);
            int_taken += 1;
        }
        if mantissa >= ENOUGH {
            let int_len = i64::try_from(sh.int_digits.len()).unwrap_or(0);
            let used = i64::try_from(int_taken).unwrap_or(0);
            exponent = (int_len - used) * 4;
        } else {
            let mut frac_taken = 0usize;
            for &c in &sh.frac_digits {
                if mantissa >= ENOUGH {
                    break;
                }
                mantissa = mantissa * 16 + hex_digit(c);
                frac_taken += 1;
            }
            exponent = -i64::try_from(frac_taken).unwrap_or(0) * 4;
        }
        exponent += sh.exp;
    }
    convert_hex(mantissa, exponent, many_digits, negative)
}

/// Zig's convertHex for f64.
fn convert_hex(mut mantissa: u64, mut exponent: i64, many_digits: bool, negative: bool) -> f64 {
    if mantissa == 0 {
        return if negative { -0.0 } else { 0.0 };
    }
    const MAX_EXP: i64 = 1023;
    const MIN_EXP: i64 = -1022;
    const MANTISSA_BITS: u32 = 52;
    const FRACTIONAL_BITS: u32 = 52;
    const EXP_BIAS: i64 = MIN_EXP - 1;
    exponent += i64::from(FRACTIONAL_BITS);
    while mantissa != 0 && mantissa >> (MANTISSA_BITS + 2) == 0 {
        mantissa <<= 1;
        exponent -= 1;
    }
    if many_digits {
        mantissa |= 1;
    }
    while mantissa >> (1 + FRACTIONAL_BITS + 2) != 0 {
        mantissa = (mantissa >> 1) | (mantissa & 1);
        exponent += 1;
    }
    while mantissa > 1 && exponent < MIN_EXP - 2 {
        mantissa = (mantissa >> 1) | (mantissa & 1);
        exponent += 1;
    }
    let mut round = mantissa & 3;
    mantissa >>= 2;
    round |= mantissa & 1;
    exponent += 2;
    if round == 3 {
        mantissa += 1;
        if mantissa == 1 << (1 + FRACTIONAL_BITS) {
            mantissa >>= 1;
            exponent += 1;
        }
    }
    if mantissa >> FRACTIONAL_BITS == 0 {
        exponent = EXP_BIAS;
    }
    if exponent > MAX_EXP {
        return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let mut bits = mantissa & ((1u64 << MANTISSA_BITS) - 1);
    let e = u64::try_from((exponent - EXP_BIAS) & 0x7FF).unwrap_or(0);
    bits |= e << MANTISSA_BITS;
    if negative {
        bits |= 1u64 << 63;
    }
    f64::from_bits(bits)
}

// ---- std.math.pow(f64, x, y) --------------------------------------------------------------------------------------

/// `std.math.pow(f64, x, y)`, Zig's own (Go's algorithm): special cases first, then x^|y| as exp(yf log x) times x
/// to the integer part by repeated squaring of frexp's significand, scaled back by ldexp. Not the C library's pow:
/// an integer power is pure arithmetic here, so it agrees with the Zig to the last bit.
pub fn pow(x: f64, y: f64) -> f64 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if y == 1.0 {
        return x;
    }
    if x == 0.0 {
        if y < 0.0 {
            return if is_odd_integer(y) { f64::INFINITY.copysign(x) } else { f64::INFINITY };
        }
        return if is_odd_integer(y) { x } else { 0.0 };
    }
    if y.is_infinite() {
        if x == -1.0 {
            return 1.0;
        }
        if (x.abs() < 1.0) == (y == f64::INFINITY) {
            return 0.0;
        }
        return f64::INFINITY;
    }
    if x.is_infinite() {
        if x == f64::NEG_INFINITY {
            return pow(1.0 / x, -y);
        }
        if y < 0.0 {
            return 0.0;
        }
        if y > 0.0 {
            return f64::INFINITY;
        }
    }
    if y == 0.5 {
        return x.sqrt();
    }
    if y == -0.5 {
        return 1.0 / x.sqrt();
    }
    let ay = y.abs();
    let mut yi = ay.trunc();
    let mut yf = ay - yi;
    if yf != 0.0 && x < 0.0 {
        return f64::NAN;
    }
    if yi >= 9_223_372_036_854_775_808.0 {
        return (y * x.zln()).zexp();
    }
    let mut a1: f64 = 1.0;
    let mut ae: i32 = 0;
    if yf != 0.0 {
        if yf > 0.5 {
            yf -= 1.0;
            yi += 1.0;
        }
        a1 = (yf * x.zln()).zexp();
    }
    let (mut x1, mut xe) = frexp(x);
    let mut i = i64_from(yi);
    while i != 0 {
        if !(-(1 << 12)..=(1 << 12)).contains(&xe) {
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
    if y < 0.0 {
        a1 = 1.0 / a1;
        ae = -ae;
    }
    ldexp(a1, ae)
}

fn is_odd_integer(x: f64) -> bool {
    if x.abs() >= 9_007_199_254_740_992.0 {
        return false;
    }
    let ip = x.trunc();
    x - ip == 0.0 && i64_from(ip) & 1 == 1
}

/// `std.math.frexp`: a significand in [0.5, 1) with x's sign, and the power of two; 0, the infinities and NaN come
/// back as they are with exponent 0.
pub fn frexp(x: f64) -> (f64, i32) {
    if x == 0.0 || !x.is_finite() {
        return (x, 0);
    }
    let bits = x.to_bits();
    let e = i32::try_from((bits >> 52) & 0x7FF).unwrap_or(0);
    if e == 0 {
        // a subnormal: scaled up by 2^64, exactly, and the power taken back
        let (m, ex) = frexp(x * 18_446_744_073_709_551_616.0);
        return (m, ex - 64);
    }
    let m = f64::from_bits((bits & !(0x7FFu64 << 52)) | (1022u64 << 52));
    (m, e - 1022)
}

/// `std.math.ldexp` (scalbn): x times 2^n, rounded once, as musl's scalbn does it.
pub fn ldexp(x: f64, n: i32) -> f64 {
    if !x.is_finite() {
        return x;
    }
    let p1023 = f64::from_bits(0x7FE0_0000_0000_0000); // 2^1023
    let pm969 = f64::from_bits(0x0360_0000_0000_0000); // 2^-1022 * 2^53
    let mut y = x;
    let mut n = n;
    if n > 1023 {
        y *= p1023;
        n -= 1023;
        if n > 1023 {
            y *= p1023;
            n -= 1023;
            if n > 1023 {
                n = 1023;
            }
        }
    } else if n < -1022 {
        y *= pm969;
        n += 1022 - 53;
        if n < -1022 {
            y *= pm969;
            n += 1022 - 53;
            if n < -1022 {
                n = -1022;
            }
        }
    }
    let biased = u64::try_from(1023 + n).unwrap_or(0);
    y * f64::from_bits(biased << 52)
}
