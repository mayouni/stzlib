//! The sixteen natives of `ring_bridge_numtheory.zig`, under the same registered names, each reading its arguments
//! through stz_seam's input rule. Written by hand for U1; unit U2's bridge generator writes this file from one source.

use crate::numtheory as nt;
use std::ffi::c_int;
use stz_seam::{Answer, Native, RppVal, call};

macro_rules! native {
    ($f:ident, $name:literal, |$a:ident| $body:expr) => {
        unsafe extern "C" fn $f(args: *const RppVal, argc: u32, out: *mut RppVal) -> c_int {
            // SAFETY: args, argc and out are as Haro passes them to every native.
            unsafe { call($name, args, argc, out, |$a| $body) }
        }
    };
}

native!(gcd, "stzengine_numtheory_gcd", |a| { a.expect(2)?; Ok(Answer::Int(nt::gcd(a.i64(1)?, a.i64(2)?))) });
native!(lcm, "stzengine_numtheory_lcm", |a| { a.expect(2)?; Ok(Answer::Int(nt::lcm(a.i64(1)?, a.i64(2)?))) });
native!(is_prime, "stzengine_numtheory_is_prime", |a| { a.expect(1)?; Ok(Answer::Int(i64::from(nt::is_prime(a.i64(1)?)))) });
native!(next_prime, "stzengine_numtheory_next_prime", |a| { a.expect(1)?; Ok(Answer::Int(nt::next_prime(a.i64(1)?))) });
native!(prev_prime, "stzengine_numtheory_prev_prime", |a| { a.expect(1)?; Ok(Answer::Int(nt::prev_prime(a.i64(1)?))) });
native!(nth_prime, "stzengine_numtheory_nth_prime", |a| { a.expect(1)?; Ok(Answer::Int(nt::nth_prime(a.i32(1)?))) });
native!(factorize, "stzengine_numtheory_factorize", |a| { a.expect(1)?; Ok(Answer::Int(i64::from(nt::factorize(a.i64(1)?)))) });
native!(factor_at, "stzengine_numtheory_factor_at", |a| { a.expect(1)?; Ok(Answer::Int(nt::factor_at(a.i32(1)?))) });
native!(fibonacci, "stzengine_numtheory_fibonacci", |a| { a.expect(1)?; Ok(Answer::Int(nt::fibonacci(a.i32(1)?))) });
native!(is_fibonacci, "stzengine_numtheory_is_fibonacci", |a| { a.expect(1)?; Ok(Answer::Int(i64::from(nt::is_fibonacci(a.i64(1)?)))) });
native!(mod_pow, "stzengine_numtheory_mod_pow", |a| { a.expect(3)?; Ok(Answer::Int(nt::mod_pow(a.i64(1)?, a.i64(2)?, a.i64(3)?))) });
native!(mod_inv, "stzengine_numtheory_mod_inv", |a| { a.expect(2)?; Ok(Answer::Int(nt::mod_inv(a.i64(1)?, a.i64(2)?))) });
native!(divisor_count, "stzengine_numtheory_divisor_count", |a| { a.expect(1)?; Ok(Answer::Int(i64::from(nt::divisor_count(a.i64(1)?)))) });
native!(divisor_sum, "stzengine_numtheory_divisor_sum", |a| { a.expect(1)?; Ok(Answer::Int(nt::divisor_sum(a.i64(1)?))) });
native!(is_perfect, "stzengine_numtheory_is_perfect", |a| { a.expect(1)?; Ok(Answer::Int(i64::from(nt::is_perfect(a.i64(1)?)))) });
native!(euler_totient, "stzengine_numtheory_euler_totient", |a| { a.expect(1)?; Ok(Answer::Int(nt::euler_totient(a.i64(1)?))) });

/// The Reg table of `ring_bridge_numtheory.zig`, in its order.
pub static NATIVES: [Native; 16] = [
    Native { name: c"stzengine_numtheory_gcd", f: gcd },
    Native { name: c"stzengine_numtheory_lcm", f: lcm },
    Native { name: c"stzengine_numtheory_is_prime", f: is_prime },
    Native { name: c"stzengine_numtheory_next_prime", f: next_prime },
    Native { name: c"stzengine_numtheory_prev_prime", f: prev_prime },
    Native { name: c"stzengine_numtheory_nth_prime", f: nth_prime },
    Native { name: c"stzengine_numtheory_factorize", f: factorize },
    Native { name: c"stzengine_numtheory_factor_at", f: factor_at },
    Native { name: c"stzengine_numtheory_fibonacci", f: fibonacci },
    Native { name: c"stzengine_numtheory_is_fibonacci", f: is_fibonacci },
    Native { name: c"stzengine_numtheory_mod_pow", f: mod_pow },
    Native { name: c"stzengine_numtheory_mod_inv", f: mod_inv },
    Native { name: c"stzengine_numtheory_divisor_count", f: divisor_count },
    Native { name: c"stzengine_numtheory_divisor_sum", f: divisor_sum },
    Native { name: c"stzengine_numtheory_is_perfect", f: is_perfect },
    Native { name: c"stzengine_numtheory_euler_totient", f: euler_totient },
];
