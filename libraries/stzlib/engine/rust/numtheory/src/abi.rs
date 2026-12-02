//! The sixteen C exports of `numtheory.zig`'s "C ABI exports" section: the same names, parameter and return types.
//! They are the library's export table for a host other than Haro; Haro reaches the group through `bridge.rs`.

use crate::numtheory as nt;

#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_gcd(a: i64, b: i64) -> i64 { nt::gcd(a, b) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_lcm(a: i64, b: i64) -> i64 { nt::lcm(a, b) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_is_prime(n: i64) -> i32 { nt::is_prime(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_next_prime(n: i64) -> i64 { nt::next_prime(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_prev_prime(n: i64) -> i64 { nt::prev_prime(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_nth_prime(n: i32) -> i64 { nt::nth_prime(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_factorize(n: i64) -> i32 { nt::factorize(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_factor_at(i: i32) -> i64 { nt::factor_at(i) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_fibonacci(n: i32) -> i64 { nt::fibonacci(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_is_fibonacci(n: i64) -> i32 { nt::is_fibonacci(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_mod_pow(b: i64, e: i64, m: i64) -> i64 { nt::mod_pow(b, e, m) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_mod_inv(a: i64, m: i64) -> i64 { nt::mod_inv(a, m) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_divisor_count(n: i64) -> i32 { nt::divisor_count(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_divisor_sum(n: i64) -> i64 { nt::divisor_sum(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_is_perfect(n: i64) -> i32 { nt::is_perfect(n) }
#[unsafe(no_mangle)] pub extern "C" fn stz_numtheory_euler_totient(n: i64) -> i64 { nt::euler_totient(n) }
