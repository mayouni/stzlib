//! Extended numeric operations: big integers of any size (handles), base conversion, scientific notation, the
//! shortest plain decimal of a double, and integer predicates on i64.
//!
//! Ported from `engine/src/number.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_number.zig`. number.zig's big integers are Zig's `std.math.big.int.Managed`; here `BigInt`, a sign and a
//! magnitude of 32-bit limbs, with the same semantics: division truncates toward 0 and the remainder takes the
//! dividend's sign, gcd is on magnitudes, a number text is read with an optional leading -, _ skipped and the digits
//! of its base in either case (`Mutable.setString`, `std.fmt.charToDigit`), and written in lower case. A zero is never
//! negative here; Zig can hold a negative zero (from "-0", or 0 * -5), which reads everywhere as zero, so nothing the
//! bridge answers differs.
//!
//! The null handle 0 is "no big integer", as `getHandle` reads it: every function takes `Option<&BigInt>` and answers
//! None as number.zig answers a null pointer. The seam refuses a stale or foreign handle.
//!
//! Differences from the Zig, each a divergence in the batch's report; in each, the Zig stops the host process
//! (ReleaseSafe), cuts a text, or answers 0 for a number it cannot give:
//!
//! * to_string and to_string_base answer the whole text; the bridge copies at most 4096 bytes of it;
//! * to_int and from_base refuse a big integer outside i64, where number.zig answers 0 (`toInt(i64) catch 0`);
//! * div and mod by zero are refused (Zig's `divTrunc` asserts, which stops the host);
//! * a base or a shift count past 255 is refused (the bridge's `@intFromFloat` to u8 stops the host);
//! * the i64 utilities refuse where their arithmetic overflows (gcd or digit_count of -2^63, lcm or reverse_digits
//!   past i64), and is_palindrome answers 0 when the reverse passes i64, since such a number is no palindrome;
//! * to_scientific refuses a number whose mantissa number.zig's arithmetic makes infinite (a subnormal: 10 to its
//!   exponent underflows to 0), and from_scientific an exponent past i32.
//!
//! to_scientific and from_scientific keep number.zig's own floating-point steps: its `std.math.pow` (repeated squaring
//! of frexp(10), then `ldexp`), ported below, since it differs from a correctly rounded power of ten past 10^22.

use std::cmp::Ordering;
use stz_zmath::ZigMath;

// ---- the big integer ------------------------------------------------------------------------------------------------

/// A big integer: a sign and a magnitude, little-endian limbs of 32 bits with no zero limb at the top. Zero is the
/// empty magnitude, never negative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BigInt {
    neg: bool,
    mag: Vec<u32>,
}

/// The low 32 bits of x.
fn lo32(x: u64) -> u32 {
    u32::try_from(x & 0xFFFF_FFFF).unwrap_or(0)
}

fn trim(v: &mut Vec<u32>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}

fn mag_cmp(a: &[u32], b: &[u32]) -> Ordering {
    if a.len() != b.len() {
        return a.len().cmp(&b.len());
    }
    for i in (0..a.len()).rev() {
        match a[i].cmp(&b[i]) {
            Ordering::Equal => continue,
            o => return o,
        }
    }
    Ordering::Equal
}

fn mag_add(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(long.len() + 1);
    let mut carry: u64 = 0;
    for i in 0..long.len() {
        let s = u64::from(long[i]) + short.get(i).map_or(0, |&x| u64::from(x)) + carry;
        out.push(lo32(s));
        carry = s >> 32;
    }
    if carry > 0 {
        out.push(lo32(carry));
    }
    out
}

/// a - b, for a >= b.
fn mag_sub(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow: u64 = 0;
    for i in 0..a.len() {
        let x = u64::from(a[i]);
        let y = b.get(i).map_or(0, |&v| u64::from(v)) + borrow;
        if x >= y {
            out.push(lo32(x - y));
            borrow = 0;
        } else {
            out.push(lo32(x + (1u64 << 32) - y));
            borrow = 1;
        }
    }
    trim(&mut out);
    out
}

fn mag_mul(a: &[u32], b: &[u32]) -> Vec<u32> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        let mut carry: u64 = 0;
        let x = u64::from(x);
        for (j, &y) in b.iter().enumerate() {
            // (2^32 - 1)^2 + 2 (2^32 - 1) < 2^64
            let t = x * u64::from(y) + u64::from(out[i + j]) + carry;
            out[i + j] = lo32(t);
            carry = t >> 32;
        }
        out[i + b.len()] = lo32(carry);
    }
    trim(&mut out);
    out
}

/// The magnitude divided by a single limb d (d > 0): the quotient and the remainder.
fn mag_divrem_small(a: &[u32], d: u32) -> (Vec<u32>, u32) {
    let d = u64::from(d);
    let mut q = vec![0u32; a.len()];
    let mut r: u64 = 0;
    for i in (0..a.len()).rev() {
        let cur = (r << 32) | u64::from(a[i]);
        q[i] = lo32(cur / d);
        r = cur % d;
    }
    trim(&mut q);
    (q, lo32(r))
}

/// u divided by v (v not zero): the quotient and the remainder, by Knuth's algorithm D.
fn mag_divrem(u: &[u32], v: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if mag_cmp(u, v) == Ordering::Less {
        return (Vec::new(), u.to_vec());
    }
    if v.len() == 1 {
        let (q, r) = mag_divrem_small(u, v[0]);
        let mut rv = vec![r];
        trim(&mut rv);
        return (q, rv);
    }
    let n = v.len();
    let m = u.len();
    // normalise: shift both so the divisor's top limb has its top bit set
    let s = v[n - 1].leading_zeros();
    let shl = |x: &[u32], extra: bool| -> Vec<u32> {
        let mut out = Vec::with_capacity(x.len() + 1);
        let mut prev: u64 = 0;
        for &limb in x {
            let cur = u64::from(limb);
            out.push(lo32((cur << s) | (prev >> (32 - s))));
            prev = cur;
        }
        if extra {
            out.push(lo32(prev >> (32 - s)));
        }
        out
    };
    let vn = shl(v, false);
    let mut un = shl(u, true);
    let b: u64 = 1u64 << 32;
    let vtop = u64::from(vn[n - 1]);
    let vsec = u64::from(vn[n - 2]);
    let mut q = vec![0u32; m - n + 1];
    for j in (0..=(m - n)).rev() {
        let num = (u64::from(un[j + n]) << 32) | u64::from(un[j + n - 1]);
        let mut qhat = num / vtop;
        let mut rhat = num % vtop;
        while qhat >= b || qhat * vsec > ((rhat << 32) | u64::from(un[j + n - 2])) {
            qhat -= 1;
            rhat += vtop;
            if rhat >= b {
                break;
            }
        }
        // un[j .. j+n] -= qhat * vn
        let mut borrow: u64 = 0;
        let mut carry: u64 = 0;
        for i in 0..n {
            let p = qhat * u64::from(vn[i]) + carry;
            carry = p >> 32;
            let sub = (p & 0xFFFF_FFFF) + borrow;
            let cur = u64::from(un[i + j]);
            if cur >= sub {
                un[i + j] = lo32(cur - sub);
                borrow = 0;
            } else {
                un[i + j] = lo32(cur + b - sub);
                borrow = 1;
            }
        }
        let cur = u64::from(un[j + n]);
        let sub = carry + borrow;
        let negative = cur < sub;
        un[j + n] = lo32(cur.wrapping_sub(sub));
        if negative {
            // qhat was one too large: add the divisor back
            qhat -= 1;
            let mut c: u64 = 0;
            for i in 0..n {
                let t = u64::from(un[i + j]) + u64::from(vn[i]) + c;
                un[i + j] = lo32(t);
                c = t >> 32;
            }
            un[j + n] = lo32(u64::from(un[j + n]) + c);
        }
        q[j] = lo32(qhat);
    }
    trim(&mut q);
    // the remainder is un's low n limbs, shifted back
    let mut r = Vec::with_capacity(n);
    for i in 0..n {
        let lo = u64::from(un[i]) >> s;
        let hi = (u64::from(un[i + 1]) << (32 - s)) & 0xFFFF_FFFF;
        r.push(lo32(if s == 0 { u64::from(un[i]) } else { lo | hi }));
    }
    trim(&mut r);
    (q, r)
}

impl BigInt {
    fn zero() -> BigInt {
        BigInt { neg: false, mag: Vec::new() }
    }

    fn make(neg: bool, mut mag: Vec<u32>) -> BigInt {
        trim(&mut mag);
        let neg = neg && !mag.is_empty();
        BigInt { neg, mag }
    }

    fn from_u64(neg: bool, x: u64) -> BigInt {
        BigInt::make(neg, vec![lo32(x), lo32(x >> 32)])
    }

    fn from_i64(n: i64) -> BigInt {
        BigInt::from_u64(n < 0, n.unsigned_abs())
    }

    fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }

    fn order(&self, other: &BigInt) -> Ordering {
        match (self.neg, other.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => mag_cmp(&self.mag, &other.mag),
            (true, true) => mag_cmp(&other.mag, &self.mag),
        }
    }

    fn add(&self, other: &BigInt) -> BigInt {
        if self.neg == other.neg {
            return BigInt::make(self.neg, mag_add(&self.mag, &other.mag));
        }
        match mag_cmp(&self.mag, &other.mag) {
            Ordering::Less => BigInt::make(other.neg, mag_sub(&other.mag, &self.mag)),
            _ => BigInt::make(self.neg, mag_sub(&self.mag, &other.mag)),
        }
    }

    fn negated(&self) -> BigInt {
        BigInt::make(!self.neg, self.mag.clone())
    }

    fn mul(&self, other: &BigInt) -> BigInt {
        BigInt::make(self.neg != other.neg, mag_mul(&self.mag, &other.mag))
    }

    /// Zig's `divTrunc`: the quotient toward 0, the remainder with the dividend's sign. None for a zero divisor.
    fn div_trunc(&self, other: &BigInt) -> Option<(BigInt, BigInt)> {
        if other.is_zero() {
            return None;
        }
        let (q, r) = mag_divrem(&self.mag, &other.mag);
        Some((BigInt::make(self.neg != other.neg, q), BigInt::make(self.neg, r)))
    }

    /// The number of bits of the magnitude (`bitCountAbs`): 0 for zero.
    fn bit_count_abs(&self) -> usize {
        match self.mag.last() {
            None => 0,
            Some(&top) => {
                let top_bits = usize::try_from(32 - top.leading_zeros()).unwrap_or(32);
                (self.mag.len() - 1) * 32 + top_bits
            }
        }
    }

    /// `toInt(i64)`: None when the value is outside i64.
    fn to_i64(&self) -> Option<i64> {
        if self.mag.len() > 2 {
            return None;
        }
        let lo = self.mag.first().map_or(0, |&x| u64::from(x));
        let hi = self.mag.get(1).map_or(0, |&x| u64::from(x));
        let m = (hi << 32) | lo;
        if self.neg {
            if m == 1u64 << 63 {
                Some(i64::MIN)
            } else {
                i64::try_from(m).ok().map(|x| -x)
            }
        } else {
            i64::try_from(m).ok()
        }
    }

    /// The text of the value in `base` (2 to 36), digits in lower case, - before a negative value.
    fn to_text(&self, base: u32) -> Vec<u8> {
        const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
        if self.is_zero() {
            return b"0".to_vec();
        }
        // the largest power of base in one limb, and how many digits it holds
        let mut chunk: u64 = u64::from(base);
        let mut per: usize = 1;
        while chunk * u64::from(base) <= u64::from(u32::MAX) {
            chunk *= u64::from(base);
            per += 1;
        }
        let chunk = lo32(chunk);
        let mut rev: Vec<u8> = Vec::new();
        let mut cur = self.mag.clone();
        while !cur.is_empty() {
            let (q, mut r) = mag_divrem_small(&cur, chunk);
            cur = q;
            for _ in 0..per {
                if cur.is_empty() && r == 0 {
                    break;
                }
                rev.push(DIGITS[usize::try_from(r % base).unwrap_or(0)]);
                r /= base;
            }
        }
        if self.neg {
            rev.push(b'-');
        }
        rev.reverse();
        rev
    }

    /// `Mutable.setString`: an optional leading -, then digits of `base` in either case, _ skipped. None for any other
    /// character (std.fmt.charToDigit's InvalidCharacter).
    fn parse(base: u32, text: &[u8]) -> Option<BigInt> {
        let (neg, digits) = match text.first() {
            Some(b'-') => (true, &text[1..]),
            _ => (false, text),
        };
        let mut mag: Vec<u32> = Vec::new();
        for &ch in digits {
            if ch == b'_' {
                continue;
            }
            let d = match ch {
                b'0'..=b'9' => u32::from(ch - b'0'),
                b'A'..=b'Z' => u32::from(ch - b'A') + 10,
                b'a'..=b'z' => u32::from(ch - b'a') + 10,
                _ => return None,
            };
            if d >= base {
                return None;
            }
            // mag = mag * base + d
            let mut carry = u64::from(d);
            for limb in mag.iter_mut() {
                let t = u64::from(*limb) * u64::from(base) + carry;
                *limb = lo32(t);
                carry = t >> 32;
            }
            if carry > 0 {
                mag.push(lo32(carry));
            }
        }
        Some(BigInt::make(neg, mag))
    }

    /// `Managed.pow`: a^0 = 1 (0^0 too), the sign negative only for a negative base and an odd exponent. None when the
    /// result's memory cannot be had, as the Zig answers null when its allocation fails.
    fn pow(&self, e: u32) -> Option<BigInt> {
        if e == 0 {
            return Some(BigInt::from_i64(1));
        }
        if e == 1 {
            return Some(self.clone());
        }
        if self.is_zero() {
            return Some(BigInt::zero());
        }
        let neg = self.neg && (e & 1) == 1;
        if self.mag.len() == 1 && self.mag[0] == 1 {
            return Some(BigInt::make(neg, vec![1]));
        }
        // the limbs the result needs (calcPowLimbsBufferLen): asked of the allocator first, as the Zig does
        let bits = self.bit_count_abs().checked_mul(usize::try_from(e).ok()?)?;
        let mut probe: Vec<u32> = Vec::new();
        probe.try_reserve_exact(bits / 32 + 2).ok()?;
        drop(probe);
        let mut result: Vec<u32> = vec![1];
        let mut base = self.mag.clone();
        let mut k = e;
        loop {
            if k & 1 == 1 {
                result = mag_mul(&result, &base);
            }
            k >>= 1;
            if k == 0 {
                break;
            }
            base = mag_mul(&base, &base);
        }
        Some(BigInt::make(neg, result))
    }

    /// gcd of the magnitudes (Euclid on the magnitudes); gcd(n, 0) = |n|.
    fn gcd(&self, other: &BigInt) -> BigInt {
        let mut a = self.mag.clone();
        let mut b = other.mag.clone();
        while !b.is_empty() {
            let (_, r) = mag_divrem(&a, &b);
            a = b;
            b = r;
        }
        BigInt::make(false, a)
    }
}

/// A base read into a u8 by the bridge: refused past 255.
fn base_u8(base: u16, k: usize) -> Result<u32, String> {
    u8::try_from(base).map(u32::from).map_err(|_| format!("argument {k} is {base}, outside the range of an unsigned 8-bit integer"))
}

// ---- the big integer natives ----------------------------------------------------------------------------------------

pub fn from_int(n: i64) -> BigInt {
    BigInt::from_i64(n)
}

pub fn from_string(text: &[u8]) -> Option<BigInt> {
    if text.is_empty() {
        return None;
    }
    BigInt::parse(10, text)
}

pub fn free(b: Option<BigInt>) {
    drop(b);
}

pub fn add(a: Option<&BigInt>, b: Option<&BigInt>) -> Option<BigInt> {
    Some(a?.add(b?))
}

pub fn sub(a: Option<&BigInt>, b: Option<&BigInt>) -> Option<BigInt> {
    let (va, vb) = (a?, b?);
    Some(va.add(&vb.negated()))
}

pub fn mul(a: Option<&BigInt>, b: Option<&BigInt>) -> Option<BigInt> {
    Some(a?.mul(b?))
}

pub fn div(a: Option<&BigInt>, b: Option<&BigInt>) -> Result<Option<BigInt>, String> {
    let (Some(va), Some(vb)) = (a, b) else { return Ok(None) };
    va.div_trunc(vb).map(|(q, _)| Some(q)).ok_or_else(|| String::from("a division by zero"))
}

pub fn modulo(a: Option<&BigInt>, b: Option<&BigInt>) -> Result<Option<BigInt>, String> {
    let (Some(va), Some(vb)) = (a, b) else { return Ok(None) };
    va.div_trunc(vb).map(|(_, r)| Some(r)).ok_or_else(|| String::from("a remainder by zero"))
}

pub fn gcd(a: Option<&BigInt>, b: Option<&BigInt>) -> Option<BigInt> {
    Some(a?.gcd(b?))
}

pub fn negate(a: Option<&BigInt>) -> Option<BigInt> {
    Some(a?.negated())
}

pub fn abs(a: Option<&BigInt>) -> Option<BigInt> {
    Some(BigInt::make(false, a?.mag.clone()))
}

pub fn pow(a: Option<&BigInt>, e: u32) -> Option<BigInt> {
    a?.pow(e)
}

pub fn compare(a: Option<&BigInt>, b: Option<&BigInt>) -> i32 {
    let (Some(va), Some(vb)) = (a, b) else { return 0 };
    match va.order(vb) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

pub fn equals(a: Option<&BigInt>, b: Option<&BigInt>) -> i32 {
    if compare(a, b) == 0 { 1 } else { 0 }
}

pub fn is_zero(a: Option<&BigInt>) -> i32 {
    match a {
        None => 1,
        Some(v) => {
            if v.is_zero() {
                1
            } else {
                0
            }
        }
    }
}

pub fn is_negative(a: Option<&BigInt>) -> i32 {
    match a {
        Some(v) if v.neg && !v.is_zero() => 1,
        _ => 0,
    }
}

pub fn to_int(a: Option<&BigInt>) -> Result<i64, String> {
    let Some(v) = a else { return Ok(0) };
    v.to_i64().ok_or_else(|| String::from("the big integer is outside the range of a 64-bit integer"))
}

pub fn to_string(a: Option<&BigInt>) -> Vec<u8> {
    a.map_or_else(|| b"0".to_vec(), |v| v.to_text(10))
}

pub fn to_string_base(a: Option<&BigInt>, base: u16) -> Result<Vec<u8>, String> {
    let base = base_u8(base, 2)?;
    let Some(v) = a else { return Ok(b"0".to_vec()) };
    if !(2..=36).contains(&base) {
        return Ok(b"0".to_vec());
    }
    Ok(v.to_text(base))
}

pub fn clone(a: Option<&BigInt>) -> Option<BigInt> {
    a.cloned()
}

pub fn bit_count(a: Option<&BigInt>) -> usize {
    a.map_or(0, BigInt::bit_count_abs)
}

pub fn from_string_base(text: &[u8], base: u16) -> Result<Option<BigInt>, String> {
    let base = base_u8(base, 2)?;
    if text.is_empty() || !(2..=36).contains(&base) {
        return Ok(None);
    }
    Ok(BigInt::parse(base, text))
}

// ---- the i64 utilities: number.zig's arithmetic, with overflow checks (a panic is refused at the seam) ---------------

/// Zig's `@mod`: the remainder with the divisor's sign.
fn mod_floor(a: i64, b: i64) -> i64 {
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) { r + b } else { r }
}

pub fn number_gcd(a: i64, b: i64) -> i64 {
    let mut x = if a < 0 { -a } else { a };
    let mut y = if b < 0 { -b } else { b };
    while y != 0 {
        let t = mod_floor(x, y);
        x = y;
        y = t;
    }
    x
}

pub fn number_lcm(a: i64, b: i64) -> i64 {
    if a == 0 || b == 0 {
        return 0;
    }
    let g = number_gcd(a, b);
    let abs_a = if a < 0 { -a } else { a };
    let abs_b = if b < 0 { -b } else { b };
    (abs_a / g) * abs_b
}

pub fn is_prime(n: i64) -> i32 {
    if n < 2 {
        return 0;
    }
    if n < 4 {
        return 1;
    }
    if mod_floor(n, 2) == 0 || mod_floor(n, 3) == 0 {
        return 0;
    }
    let mut i: i64 = 5;
    while i * i <= n {
        if mod_floor(n, i) == 0 || mod_floor(n, i + 2) == 0 {
            return 0;
        }
        i += 6;
    }
    1
}

pub fn factorial(n: u32) -> BigInt {
    let mut result = BigInt::from_i64(1);
    if n <= 1 {
        return result;
    }
    let mut i: u32 = 2;
    while i <= n {
        result = result.mul(&BigInt::from_i64(i64::from(i)));
        if i == u32::MAX {
            break;
        }
        i += 1;
    }
    result
}

pub fn fibonacci(n: u32) -> BigInt {
    if n == 0 {
        return BigInt::zero();
    }
    if n <= 2 {
        return BigInt::from_i64(1);
    }
    let mut a = BigInt::zero();
    let mut b = BigInt::from_i64(1);
    let mut result = BigInt::zero();
    let mut i: u32 = 2;
    while i <= n {
        result = a.add(&b);
        a = b;
        b = result.clone();
        if i == u32::MAX {
            break;
        }
        i += 1;
    }
    result
}

/// The sum of the proper divisors of n > 1, as number.zig's three loops sum them.
fn proper_divisor_sum(n: i64) -> i64 {
    let mut sum: i64 = 1;
    let mut i: i64 = 2;
    while i * i <= n {
        if mod_floor(n, i) == 0 {
            sum += i;
            let other = n / i;
            if other != i {
                sum += other;
            }
        }
        i += 1;
    }
    sum
}

pub fn is_perfect(n: i64) -> i32 {
    if n <= 1 {
        return 0;
    }
    if proper_divisor_sum(n) == n { 1 } else { 0 }
}

pub fn digit_count(n: i64) -> i32 {
    let mut x = if n < 0 { -n } else { n };
    if x == 0 {
        return 1;
    }
    let mut count: i32 = 0;
    while x > 0 {
        x /= 10;
        count += 1;
    }
    count
}

pub fn digit_sum(n: i64) -> i64 {
    let mut x = if n < 0 { -n } else { n };
    if x == 0 {
        return 0;
    }
    let mut sum: i64 = 0;
    while x > 0 {
        sum += mod_floor(x, 10);
        x /= 10;
    }
    sum
}

/// number.zig's reverse_digits, its arithmetic checked: None where it passes i64.
fn reverse_checked(n: i64) -> Option<i64> {
    let negative = n < 0;
    let mut x = if negative { n.checked_neg()? } else { n };
    let mut result: i64 = 0;
    while x > 0 {
        result = result.checked_mul(10)?.checked_add(mod_floor(x, 10))?;
        x /= 10;
    }
    Some(if negative { -result } else { result })
}

pub fn reverse_digits(n: i64) -> i64 {
    match reverse_checked(n) {
        Some(r) => r,
        None => panic!("the reverse of {n} passes the range of a 64-bit integer"),
    }
}

pub fn is_palindrome(n: i64) -> i32 {
    if n < 0 {
        return 0;
    }
    // a number whose reverse passes i64 is not its own reverse
    match reverse_checked(n) {
        Some(r) if r == n => 1,
        _ => 0,
    }
}

pub fn to_base(n: i64, base: u16) -> Result<Vec<u8>, String> {
    let base = base_u8(base, 2)?;
    if !(2..=36).contains(&base) {
        return Ok(b"0".to_vec());
    }
    Ok(BigInt::from_i64(n).to_text(base))
}

pub fn from_base(text: &[u8], base: u16) -> Result<i64, String> {
    let base = base_u8(base, 2)?;
    if text.is_empty() || !(2..=36).contains(&base) {
        return Ok(0);
    }
    let Some(v) = BigInt::parse(base, text) else { return Ok(0) };
    v.to_i64().ok_or_else(|| String::from("the number is outside the range of a 64-bit integer"))
}

pub fn bitwise_and(a: i64, b: i64) -> i64 {
    a & b
}

pub fn bitwise_or(a: i64, b: i64) -> i64 {
    a | b
}

pub fn bitwise_xor(a: i64, b: i64) -> i64 {
    a ^ b
}

pub fn bitwise_not(a: i64) -> i64 {
    !a
}

/// `a << n`: the bits shifted out are lost (Zig's `<<` on i64), 0 for n of 64 and more.
pub fn bitwise_lshift(a: i64, n: u16) -> Result<i64, String> {
    let n = base_u8(n, 2)?;
    if n >= 64 {
        return Ok(0);
    }
    Ok(a.cast_unsigned().wrapping_shl(n).cast_signed())
}

/// A logical shift right of a's 64 bits, 0 for n of 64 and more.
pub fn bitwise_rshift(a: i64, n: u16) -> Result<i64, String> {
    let n = base_u8(n, 2)?;
    if n >= 64 {
        return Ok(0);
    }
    Ok((a.cast_unsigned() >> n).cast_signed())
}

pub fn is_even(n: i64) -> i32 {
    if mod_floor(n, 2) == 0 { 1 } else { 0 }
}

pub fn is_odd(n: i64) -> i32 {
    if mod_floor(n, 2) != 0 { 1 } else { 0 }
}

pub fn is_armstrong(n: i64) -> i32 {
    if n < 0 {
        return 0;
    }
    let digits = digit_count(n);
    let mut x = n;
    let mut sum: i64 = 0;
    while x > 0 {
        let d = mod_floor(x, 10);
        let mut power: i64 = 1;
        let mut j: i32 = 0;
        while j < digits {
            power *= d;
            j += 1;
        }
        sum += power;
        x /= 10;
    }
    if sum == n { 1 } else { 0 }
}

pub fn is_abundant(n: i64) -> i32 {
    if n <= 1 {
        return 0;
    }
    if proper_divisor_sum(n) > n { 1 } else { 0 }
}

pub fn is_deficient(n: i64) -> i32 {
    if n <= 1 {
        return 0;
    }
    if proper_divisor_sum(n) < n { 1 } else { 0 }
}

// ---- floating point: number.zig's own steps ----------------------------------------------------------------------------

/// Zig's `@floatFromInt` of a u64: the nearest double. No `try_from` exists for it; `as` rounds the same way.
fn float_from_u64(x: u64) -> f64 {
    x as f64
}

/// Zig's `@intFromFloat` to u64: the value toward 0, or None where no u64 holds it (ReleaseSafe stops the host).
fn u64_from_float(f: f64) -> Option<u64> {
    stz_seam::exact_u64(f.trunc())
}

/// `std.math.frexp` of a normal double: a significand in [0.5, 1) and an exponent, x = significand * 2^exponent.
fn frexp(x: f64) -> (f64, i32) {
    let bits = x.to_bits();
    let biased = i32::try_from((bits >> 52) & 0x7ff).unwrap_or(0);
    let significand = f64::from_bits((bits & !(0x7ffu64 << 52)) | (1022u64 << 52));
    (significand, biased - 1022)
}

/// `std.math.ldexp` for f64, as ldexp.zig writes it: x * 2^n, rounded to nearest (ties to even) when it underflows.
fn ldexp(x: f64, n: i32) -> f64 {
    const MANTISSA_BITS: u32 = 52;
    const MAX_BIASED_EXPONENT: i32 = 2 * 1023;
    const MANTISSA_MASK: u64 = (1u64 << MANTISSA_BITS) - 1;
    let repr = x.to_bits();
    let sign_bit = repr & (1u64 << 63);
    if x.is_nan() || !x.is_finite() {
        return x;
    }
    let mut exponent = i32::try_from((repr << 1) >> (MANTISSA_BITS + 1)).unwrap_or(0);
    if exponent == 0 {
        exponent += 11 - i32::try_from((repr << 1).leading_zeros()).unwrap_or(64);
    }
    if n >= 0 {
        if n > MAX_BIASED_EXPONENT - exponent {
            return f64::from_bits(f64::INFINITY.to_bits() | sign_bit);
        } else if exponent + n <= 0 {
            let sh = u32::try_from(n).unwrap_or(0);
            return f64::from_bits((repr << sh) | sign_bit);
        } else if exponent <= 0 {
            let mut result = u64::try_from(n + exponent).unwrap_or(0) << MANTISSA_BITS;
            result |= (repr << u32::try_from(1 - exponent).unwrap_or(0)) & MANTISSA_MASK;
            return f64::from_bits(result | sign_bit);
        }
        return f64::from_bits(repr + (u64::try_from(n).unwrap_or(0) << MANTISSA_BITS));
    }
    if n <= -exponent {
        if n < -(52 + exponent) {
            return f64::from_bits(sign_bit); // severe underflow: +/- 0
        }
        let shift = u32::try_from((-n).min(-(exponent + n) + 1)).unwrap_or(1);
        let exact_tie = repr.trailing_zeros() == shift - 1;
        let mut result = repr & MANTISSA_MASK;
        result |= u64::from(exponent > 0) << MANTISSA_BITS;
        result >>= shift - 1;
        result = ((result + 1) >> 1) & !u64::from(exact_tie);
        return f64::from_bits(result | sign_bit);
    }
    f64::from_bits(repr - (u64::try_from(-n).unwrap_or(0) << MANTISSA_BITS))
}

/// `std.math.pow(f64, x, y)` for the cases number.zig reaches: x = 10 and y a whole number (an exponent).
fn zig_pow(x: f64, y: f64) -> f64 {
    if y == 0.0 || x == 1.0 {
        return 1.0;
    }
    if x.is_nan() || y.is_nan() {
        return f64::NAN;
    }
    if y == 1.0 {
        return x;
    }
    let yi = y.abs().trunc();
    let yf = y.abs() - yi;
    if yf != 0.0 || x <= 0.0 || !x.is_finite() || !y.is_finite() {
        // not reached: number.zig asks only for 10 to a whole power
        return stz_zmath::pow(x, y);
    }
    if yi >= 9_223_372_036_854_775_808.0 {
        return (y * x.zln()).zexp();
    }
    let mut a1: f64 = 1.0;
    let mut ae: i32 = 0;
    let (mut x1, mut xe) = frexp(x);
    // yi is whole and below 2^63, checked above
    let mut i: i64 = stz_seam::exact_i64(yi).unwrap_or(0);
    const OVERFLOW_SHIFT: i32 = 11 + 1;
    while i != 0 {
        if xe < -(1 << OVERFLOW_SHIFT) || (1 << OVERFLOW_SHIFT) < xe {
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

/// One digit 0 to 9 as its character.
fn digit_char(d: u64) -> u8 {
    b'0' + u8::try_from(d % 10).unwrap_or(0)
}

pub fn to_scientific(n: f64) -> Result<Vec<u8>, String> {
    if n == 0.0 {
        return Ok(b"0e+00".to_vec());
    }
    let refuse = || format!("number.zig's arithmetic gives {n} no mantissa (10 to its exponent is 0 or infinite)");
    let abs_n = n.abs();
    let log10_val = abs_n.zlog10();
    let exp_f = log10_val.floor();
    let exp_i = stz_seam::exact_i64(exp_f).and_then(|e| i32::try_from(e).ok()).ok_or_else(refuse)?;
    let mantissa = n / zig_pow(10.0, exp_f);

    let mut tmp: Vec<u8> = Vec::new();
    if mantissa < 0.0 {
        tmp.push(b'-');
    }
    let abs_m = mantissa.abs();
    let int_part = u64_from_float(abs_m).ok_or_else(refuse)?;
    let frac_part = abs_m - float_from_u64(int_part);
    if int_part < 10 {
        tmp.push(digit_char(int_part));
    } else {
        tmp.push(b'1');
    }
    if frac_part > 1e-10 {
        tmp.push(b'.');
        let mut frac = frac_part;
        let mut digits: u32 = 0;
        while digits < 15 && frac > 1e-15 {
            frac *= 10.0;
            let d = u64_from_float(frac).ok_or_else(refuse)?;
            tmp.push(digit_char(d));
            frac -= float_from_u64(d);
            digits += 1;
        }
        while tmp.last() == Some(&b'0') {
            tmp.pop();
        }
        if tmp.last() == Some(&b'.') {
            tmp.pop();
        }
    }
    tmp.push(b'e');
    tmp.push(if exp_i >= 0 { b'+' } else { b'-' });
    let abs_exp = u64::from(exp_i.unsigned_abs());
    if abs_exp >= 100 {
        tmp.push(digit_char(abs_exp / 100));
        tmp.push(digit_char((abs_exp / 10) % 10));
        tmp.push(digit_char(abs_exp % 10));
    } else {
        tmp.push(digit_char(abs_exp / 10));
        tmp.push(digit_char(abs_exp % 10));
    }
    Ok(tmp)
}

/// The shortest PLAIN decimal that reads back as the same double; empty for NaN and the infinities.
///
/// number.zig tries the precisions 0 to 340 with Zig's `{d:.N}` and keeps the first that parses back to n. Zig renders
/// a precision by rounding the SHORTEST digits of n (Ryu), so the first precision that round-trips is the number of
/// decimals of the shortest digits, and its text is those digits in plain form: what Rust's `{}` writes for an f64
/// (the shortest round-trip digits, never an exponent). Its length is at most 326, inside the bridge's 512.
pub fn plain_shortest(n: f64) -> Vec<u8> {
    if n.is_nan() || n.is_infinite() {
        return Vec::new();
    }
    format!("{n}").into_bytes()
}

/// number.zig's parseFloat: digits before a point as the whole part, after it as tenths, hundredths...; - or + first;
/// any other byte skipped.
fn parse_float(s: &[u8]) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let (neg, start) = match s[0] {
        b'-' => (true, 1),
        b'+' => (false, 1),
        _ => (false, 0),
    };
    let mut int_part: f64 = 0.0;
    let mut i = start;
    while i < s.len() && s[i] != b'.' {
        if s[i].is_ascii_digit() {
            int_part = int_part * 10.0 + f64::from(s[i] - b'0');
        }
        i += 1;
    }
    let mut frac_part: f64 = 0.0;
    if i < s.len() && s[i] == b'.' {
        i += 1;
        let mut divisor: f64 = 10.0;
        while i < s.len() {
            if s[i].is_ascii_digit() {
                frac_part += f64::from(s[i] - b'0') / divisor;
                divisor *= 10.0;
            }
            i += 1;
        }
    }
    let result = int_part + frac_part;
    if neg { -result } else { result }
}

/// number.zig's parseInt into i32, its arithmetic checked: an exponent past i32 is refused.
fn parse_int(s: &[u8]) -> Result<i32, String> {
    if s.is_empty() {
        return Ok(0);
    }
    let (neg, start) = match s[0] {
        b'-' => (true, 1),
        b'+' => (false, 1),
        _ => (false, 0),
    };
    let mut val: i32 = 0;
    for &c in &s[start..] {
        if c.is_ascii_digit() {
            val = val
                .checked_mul(10)
                .and_then(|v| v.checked_add(i32::from(c - b'0')))
                .ok_or_else(|| String::from("the exponent passes the largest 32-bit integer"))?;
        }
    }
    Ok(if neg { -val } else { val })
}

pub fn from_scientific(s: &[u8]) -> Result<f64, String> {
    if s.is_empty() {
        return Ok(0.0);
    }
    let Some(ep) = s.iter().position(|&c| c == b'e' || c == b'E') else { return Ok(0.0) };
    let mantissa = parse_float(&s[..ep]);
    let exp_val = parse_int(&s[ep + 1..])?;
    Ok(mantissa * zig_pow(10.0, f64::from(exp_val)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn big(s: &str) -> BigInt {
        from_string(s.as_bytes()).unwrap()
    }

    fn txt(b: &BigInt) -> String {
        String::from_utf8(to_string(Some(b))).unwrap()
    }

    // A deterministic stream of u64s (splitmix64), for checking the arithmetic against u128.
    fn next(state: &mut u64) -> u64 {
        *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = *state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn from_u128(x: u128) -> BigInt {
        big(&x.to_string())
    }

    #[test]
    fn the_test_blocks_of_number_zig() {
        assert_eq!(to_int(Some(&from_int(12345))), Ok(12345));
        assert_eq!(txt(&big("99999999999999999999")), "99999999999999999999");
        let (a, b) = (from_int(100), from_int(200));
        assert_eq!(txt(&add(Some(&a), Some(&b)).unwrap()), "300");
        assert_eq!(txt(&sub(Some(&from_int(500)), Some(&b)).unwrap()), "300");
        assert_eq!(txt(&mul(Some(&from_int(123)), Some(&from_int(456))).unwrap()), "56088");
        assert_eq!(txt(&div(Some(&a), Some(&from_int(7))).unwrap().unwrap()), "14");
        assert_eq!(txt(&modulo(Some(&a), Some(&from_int(7))).unwrap().unwrap()), "2");
        assert_eq!(txt(&negate(Some(&from_int(42))).unwrap()), "-42");
        assert_eq!(txt(&abs(Some(&from_int(-99))).unwrap()), "99");
        assert_eq!(compare(Some(&from_int(10)), Some(&from_int(20))), -1);
        assert_eq!(is_zero(Some(&from_int(0))), 1);
        assert_eq!(is_negative(Some(&from_int(-5))), 1);
        assert_eq!(txt(&pow(Some(&from_int(2)), 10).unwrap()), "1024");
        let c = add(Some(&big("123456789012345678901234567890")), Some(&from_int(1))).unwrap();
        assert_eq!(txt(&c), "123456789012345678901234567891");
        assert_eq!(to_string_base(Some(&from_int(255)), 16).unwrap(), b"ff");
        assert_eq!(to_string_base(Some(&from_int(10)), 2).unwrap(), b"1010");
        assert_eq!(bit_count(Some(&from_int(255))), 8);
        assert_eq!(number_gcd(12, 18), 6);
        assert_eq!(number_lcm(12, 18), 36);
        assert_eq!(is_prime(97), 1);
        assert_eq!(to_int(Some(&factorial(20))), Ok(2_432_902_008_176_640_000));
        assert_eq!(to_int(Some(&fibonacci(50))), Ok(12_586_269_025));
        assert_eq!(is_perfect(28), 1);
        assert_eq!(digit_count(-12345), 5);
        assert_eq!(digit_sum(-123), 6);
        assert_eq!(reverse_digits(-123), -321);
        assert_eq!(is_palindrome(12321), 1);
        assert_eq!(compare(None, None), 0);
        assert_eq!(to_int(None), Ok(0));
        assert_eq!(to_int(from_string_base(b"77", 8).unwrap().as_ref()), Ok(63));
        assert_eq!(to_base(255, 8).unwrap(), b"377");
        assert_eq!(from_base(b"ff", 16), Ok(255));
        assert_eq!(bitwise_not(10), -11);
        assert_eq!(bitwise_lshift(10, 2), Ok(40));
        assert_eq!(bitwise_rshift(10, 2), Ok(2));
        assert_eq!(from_scientific(b"1.5e+03"), Ok(1500.0));
        assert_eq!(from_scientific(b"2.5e+02"), Ok(250.0));
        assert_eq!(is_armstrong(370), 1);
        assert_eq!(is_abundant(12), 1);
        assert_eq!(is_deficient(8), 1);
    }

    #[test]
    fn the_guards_hand_values() {
        let p64 = pow(Some(&from_int(2)), 64).unwrap();
        let p128 = mul(Some(&p64), Some(&p64)).unwrap();
        let m = sub(Some(&p128), Some(&from_int(1))).unwrap();
        let p64m1 = sub(Some(&p64), Some(&from_int(1))).unwrap();
        assert_eq!(txt(&div(Some(&m), Some(&p64m1)).unwrap().unwrap()), "18446744073709551617");
        assert_eq!(txt(&modulo(Some(&m), Some(&p64)).unwrap().unwrap()), "18446744073709551615");
        assert_eq!(to_string_base(Some(&p64), 36).unwrap(), b"3w5e11264sgsg");
        assert_eq!(txt(&div(Some(&from_int(-7)), Some(&from_int(2))).unwrap().unwrap()), "-3");
        assert_eq!(txt(&modulo(Some(&from_int(7)), Some(&from_int(-2))).unwrap().unwrap()), "1");
        assert_eq!(txt(&big("1_000_000")), "1000000");
        assert!(from_string(b"+5").is_none());
        let t30 = pow(Some(&from_int(10)), 30).unwrap();
        let g = gcd(Some(&t30), pow(Some(&from_int(2)), 100).as_ref()).unwrap();
        assert_eq!(txt(&g), "1073741824");
        assert_eq!(txt(&fibonacci(100)), "354224848179261915075");
        assert_eq!(txt(&factorial(1000)).len(), 2568);
        assert!(to_int(Some(&p64)).is_err());
        assert!(div(Some(&from_int(5)), Some(&from_int(0))).is_err());
        assert_eq!(is_palindrome(1_999_999_999_999_999_999), 0);
        assert_eq!(bitwise_lshift(1, 63), Ok(i64::MIN));
        assert_eq!(bitwise_rshift(-1, 1), Ok(i64::MAX));
        assert_eq!(to_scientific(1500.0).unwrap(), b"1.5e+03");
        assert_eq!(to_scientific(12345.0).unwrap(), b"1.234499999999999e+04");
        assert_eq!(to_scientific(0.25).unwrap(), b"2.5e-01");
        assert_eq!(to_scientific(-0.0625).unwrap(), b"-6.25e-02");
        assert_eq!(to_scientific(2f64.powi(400)).unwrap(), b"2.582249878086908e+120");
        assert_eq!(to_scientific(6.022_140_76e23).unwrap(), b"6.02214076e+23");
        assert!(to_scientific(5e-324).is_err());
        assert_eq!(plain_shortest(1e-20), b"0.00000000000000000001");
        assert_eq!(plain_shortest(1e21), b"1000000000000000000000");
        assert_eq!(from_scientific(b"-2.5e-01"), Ok(-0.25));
        assert_eq!(from_scientific(b"1.5e400"), Ok(f64::INFINITY));
        assert_eq!(zig_pow(10.0, 22.0), 1e22);
        assert_eq!(zig_pow(10.0, -1.0), 0.1);
    }

    #[test]
    fn division_and_text_agree_with_u128() {
        let mut s: u64 = 7;
        for _ in 0..4000 {
            let a = (u128::from(next(&mut s)) << 64) | u128::from(next(&mut s));
            let shift = next(&mut s) % 120;
            let b = ((u128::from(next(&mut s)) << 64) | u128::from(next(&mut s))) >> (shift + 1);
            if b == 0 {
                continue;
            }
            let (ba, bb) = (from_u128(a), from_u128(b));
            let (q, r) = ba.div_trunc(&bb).unwrap();
            assert_eq!(txt(&q), (a / b).to_string());
            assert_eq!(txt(&r), (a % b).to_string());
            assert_eq!(txt(&ba.mul(&from_u128(1))), a.to_string());
        }
        // a big identity: q * v + r = u, 0 <= r < v
        let u = pow(Some(&from_int(3)), 700).unwrap();
        let v = pow(Some(&from_int(7)), 180).unwrap();
        let (q, r) = u.div_trunc(&v).unwrap();
        assert_eq!(q.mul(&v).add(&r), u);
        assert_eq!(r.order(&v), Ordering::Less);
        let ten = pow(Some(&from_int(10)), 5000).unwrap();
        assert_eq!(txt(&ten).len(), 5001);
        assert_eq!(to_string_base(pow(Some(&from_int(2)), 20000).as_ref(), 2).unwrap().len(), 20001);
    }
}
