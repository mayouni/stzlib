//! Number theory: gcd, lcm, primality, factorization, Fibonacci, modular arithmetic, divisors.
//!
//! Carried from the October 2026 proof of concept (substrate-poc c8623e8, `rust/numtheory/src/numtheory.rs`), which
//! ported `engine/src/numtheory.zig` function for function; that Zig file is unchanged at stzlib 9f08c4dec. Two
//! changes from the proof of concept, each a divergence from the Zig column and recorded in U1's report:
//!
//! * the factor table is behind a `Mutex`, not a `static mut`: the same one table for the process, with no `unsafe`;
//! * `factor_at` answers -1 for a negative index, as it does for an index past the end. In Zig, `@intCast` of a
//!   negative index to `usize` stops the host process in ReleaseSafe.
//!
//! Every arithmetic step is the Zig one, so an overflow happens on the same inputs; built with overflow checks, it
//! panics, and stz_seam turns the panic into a refusal (Zig's ReleaseSafe stops the host).

use std::sync::Mutex;

/// Zig's `@divFloor`: the quotient rounded toward minus infinity.
#[inline]
fn div_floor(a: i64, b: i64) -> i64 {
    let q = a / b;
    if a % b != 0 && ((a < 0) != (b < 0)) { q - 1 } else { q }
}

/// Zig's `@mod`: the remainder with the divisor's sign.
#[inline]
fn mod_floor(a: i64, b: i64) -> i64 {
    let r = a % b;
    if r != 0 && ((r < 0) != (b < 0)) { r + b } else { r }
}

pub fn gcd(a_raw: i64, b_raw: i64) -> i64 {
    let mut a = if a_raw < 0 { -a_raw } else { a_raw };
    let mut b = if b_raw < 0 { -b_raw } else { b_raw };
    if a == 0 {
        return b;
    }
    if b == 0 {
        return a;
    }
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

pub fn lcm(a: i64, b: i64) -> i64 {
    if a == 0 || b == 0 {
        return 0;
    }
    let g = gcd(a, b);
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
    if n % 2 == 0 || n % 3 == 0 {
        return 0;
    }
    let mut i: i64 = 5;
    while i * i <= n {
        if n % i == 0 || n % (i + 2) == 0 {
            return 0;
        }
        i += 6;
    }
    1
}

pub fn next_prime(n: i64) -> i64 {
    if n < 2 {
        return 2;
    }
    let mut candidate = if n % 2 == 0 { n + 1 } else { n + 2 };
    while is_prime(candidate) == 0 {
        candidate += 2;
    }
    candidate
}

pub fn prev_prime(n: i64) -> i64 {
    if n <= 2 {
        return -1;
    }
    if n == 3 {
        return 2;
    }
    let mut candidate = if n % 2 == 0 { n - 1 } else { n - 2 };
    while candidate >= 2 {
        if is_prime(candidate) != 0 {
            return candidate;
        }
        candidate -= 2;
    }
    2
}

pub fn nth_prime(n: i32) -> i64 {
    if n <= 0 {
        return -1;
    }
    if n == 1 {
        return 2;
    }
    let mut count: i32 = 1;
    let mut candidate: i64 = 3;
    while count < n {
        if is_prime(candidate) != 0 {
            count += 1;
            if count == n {
                return candidate;
            }
        }
        candidate += 2;
    }
    candidate - 2
}

const MAX_FACTORS: usize = 64;

/// The one factor table of the process, as in Zig: `factorize` fills it, `factor_at` reads it.
struct Factors {
    buf: [i64; MAX_FACTORS],
    count: usize,
}

static FACTORS: Mutex<Factors> = Mutex::new(Factors { buf: [0; MAX_FACTORS], count: 0 });

fn factors() -> std::sync::MutexGuard<'static, Factors> {
    // A panic while the table was held (an overflow inside factorize, refused by the seam) leaves it as far as it
    // got; the next factorize starts it again, so the table is taken back rather than refused for good.
    FACTORS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn push(f: &mut Factors, x: i64) {
    if f.count < MAX_FACTORS {
        f.buf[f.count] = x;
        f.count += 1;
    }
}

pub fn factorize(n_raw: i64) -> i32 {
    let mut f = factors();
    f.count = 0;
    let mut n = if n_raw < 0 { -n_raw } else { n_raw };
    if n < 2 {
        return 0;
    }
    while n % 2 == 0 {
        push(&mut f, 2);
        n /= 2;
    }
    let mut i: i64 = 3;
    while i * i <= n {
        while n % i == 0 {
            push(&mut f, i);
            n /= i;
        }
        i += 2;
    }
    if n > 1 {
        push(&mut f, n);
    }
    // count is at most MAX_FACTORS (64), so it always fits
    i32::try_from(f.count).unwrap_or(i32::MAX)
}

pub fn factor_at(idx: i32) -> i64 {
    let f = factors();
    match usize::try_from(idx) {
        Ok(i) if i < f.count => f.buf[i],
        _ => -1,
    }
}

pub fn fibonacci(n: i32) -> i64 {
    if n <= 0 {
        return 0;
    }
    if n == 1 {
        return 1;
    }
    let mut a: i64 = 0;
    let mut b: i64 = 1;
    for _ in 2..=n {
        let c = a + b;
        a = b;
        b = c;
    }
    b
}

pub fn is_fibonacci(n: i64) -> i32 {
    if n < 0 {
        return 0;
    }
    if n <= 1 {
        return 1;
    }
    let mut a: i64 = 0;
    let mut b: i64 = 1;
    while b < n {
        let c = a + b;
        a = b;
        b = c;
    }
    if b == n { 1 } else { 0 }
}

pub fn mod_pow(base_raw: i64, exp_raw: i64, modulus: i64) -> i64 {
    if modulus <= 0 {
        return -1;
    }
    if modulus == 1 {
        return 0;
    }
    let mut result: i64 = 1;
    let mut b = mod_floor(base_raw, modulus);
    let mut e = exp_raw;
    while e > 0 {
        if mod_floor(e, 2) == 1 {
            result = mod_floor(result * b, modulus);
        }
        b = mod_floor(b * b, modulus);
        e = div_floor(e, 2);
    }
    result
}

pub fn mod_inv(a_raw: i64, m: i64) -> i64 {
    if m <= 0 {
        return -1;
    }
    let mut old_r = a_raw;
    let mut r = m;
    let mut old_s: i64 = 1;
    let mut s: i64 = 0;
    while r != 0 {
        let q = div_floor(old_r, r);
        let tmp_r = r;
        r = old_r - q * r;
        old_r = tmp_r;
        let tmp_s = s;
        s = old_s - q * s;
        old_s = tmp_s;
    }
    if old_r != 1 {
        return -1;
    }
    mod_floor(old_s, m)
}

pub fn divisor_count(n_raw: i64) -> i32 {
    let n = if n_raw < 0 { -n_raw } else { n_raw };
    if n == 0 {
        return 0;
    }
    if n == 1 {
        return 1;
    }
    let mut count: i32 = 0;
    let mut i: i64 = 1;
    while i * i <= n {
        if n % i == 0 {
            count += 1;
            if i != n / i {
                count += 1;
            }
        }
        i += 1;
    }
    count
}

pub fn divisor_sum(n_raw: i64) -> i64 {
    let n = if n_raw < 0 { -n_raw } else { n_raw };
    if n == 0 {
        return 0;
    }
    let mut sum: i64 = 0;
    let mut i: i64 = 1;
    while i * i <= n {
        if n % i == 0 {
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
    if n < 2 {
        return 0;
    }
    if divisor_sum(n) - n == n { 1 } else { 0 }
}

pub fn euler_totient(n_raw: i64) -> i64 {
    let mut n = if n_raw < 0 { -n_raw } else { n_raw };
    if n <= 1 {
        return n;
    }
    let mut result = n;
    let mut p: i64 = 2;
    while p * p <= n {
        if n % p == 0 {
            while n % p == 0 {
                n /= p;
            }
            result -= result / p;
        }
        p += 1;
    }
    if n > 1 {
        result -= result / n;
    }
    result
}
