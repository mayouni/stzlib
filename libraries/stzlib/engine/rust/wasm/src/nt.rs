//! The numtheory group: stz_wasm_entry.zig's four wrappers, and the sixteen C-ABI functions numtheory.zig exports of
//! its own -- all over the committed Rust port (engine/rust/numtheory/src/numtheory.rs), which has every one.

use crate::numtheory_port as n;

#[unsafe(no_mangle)]
pub extern "C" fn stz_gcd(a: i64, b: i64) -> i64 {
    n::gcd(a, b)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_is_prime(v: i64) -> i32 {
    n::is_prime(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_nth_prime(v: i32) -> i64 {
    n::nth_prime(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_fib(v: i32) -> i64 {
    n::fibonacci(v)
}

// ---- numtheory.zig's own exports -------------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_gcd(a: i64, b: i64) -> i64 {
    n::gcd(a, b)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_lcm(a: i64, b: i64) -> i64 {
    n::lcm(a, b)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_is_prime(v: i64) -> i32 {
    n::is_prime(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_next_prime(v: i64) -> i64 {
    n::next_prime(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_prev_prime(v: i64) -> i64 {
    n::prev_prime(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_nth_prime(v: i32) -> i64 {
    n::nth_prime(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_factorize(v: i64) -> i32 {
    n::factorize(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_factor_at(i: i32) -> i64 {
    n::factor_at(i)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_fibonacci(v: i32) -> i64 {
    n::fibonacci(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_is_fibonacci(v: i64) -> i32 {
    n::is_fibonacci(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_mod_pow(b: i64, e: i64, m: i64) -> i64 {
    n::mod_pow(b, e, m)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_mod_inv(a: i64, m: i64) -> i64 {
    n::mod_inv(a, m)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_divisor_count(v: i64) -> i32 {
    n::divisor_count(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_divisor_sum(v: i64) -> i64 {
    n::divisor_sum(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_is_perfect(v: i64) -> i32 {
    n::is_perfect(v)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_numtheory_euler_totient(v: i64) -> i64 {
    n::euler_totient(v)
}
