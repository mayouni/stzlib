//! The group's one random generator, for shuffle and random_items: list.zig's `g_list_prng`, Zig 0.15's
//! `std.Random.DefaultPrng` (Xoshiro256++, seeded through SplitMix64), and the two range draws list.zig asks of it
//! (`intRangeAtMost` and, through it, `uintLessThan`, Lemire's method as std/Random.zig writes it). The same seed gives
//! the same draws as the Zig library, so a seeded shuffle reorders a list the same way in both.
//!
//! Unseeded, the generator is seeded once from the system's randomness, as list.zig seeds it from std.crypto.random:
//! here from the random keys the standard library's hash maps draw from the system.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::{Mutex, PoisonError};

/// Zig's std.Random.SplitMix64.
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

/// Zig's std.Random.Xoshiro256 (xoshiro256++).
pub struct Xoshiro256 {
    s: [u64; 4],
}

impl Xoshiro256 {
    pub fn new(seed: u64) -> Xoshiro256 {
        let mut sm = SplitMix64 { s: seed };
        Xoshiro256 { s: [sm.next(), sm.next(), sm.next(), sm.next()] }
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

    /// Random.int(u64): eight bytes of `fill`, read little-endian -- one `next`, whole.
    fn int_u64(&mut self) -> u64 {
        self.next()
    }

    /// Random.uintLessThan(u64, less_than), `less_than` above 0.
    fn uint_less_than(&mut self, less_than: u64) -> u64 {
        let mut x = self.int_u64();
        let mut m = u128::from(x) * u128::from(less_than);
        let mut l = low64(m);
        if l < less_than {
            let mut t = less_than.wrapping_neg();
            if t >= less_than {
                t -= less_than;
                if t >= less_than {
                    t %= less_than;
                }
            }
            while l < t {
                x = self.int_u64();
                m = u128::from(x) * u128::from(less_than);
                l = low64(m);
            }
        }
        high64(m)
    }

    /// Random.uintAtMost(u64, at_most).
    fn uint_at_most(&mut self, at_most: u64) -> u64 {
        if at_most == u64::MAX {
            return self.int_u64();
        }
        self.uint_less_than(at_most + 1)
    }

    /// Random.intRangeAtMost(usize, at_least, at_most), `at_least <= at_most`.
    pub fn int_range_at_most(&mut self, at_least: usize, at_most: usize) -> usize {
        let span = to_u64(at_most - at_least);
        at_least + from_u64(self.uint_at_most(span))
    }
}

fn low64(m: u128) -> u64 {
    u64::try_from(m & u128::from(u64::MAX)).expect("masked to 64 bits")
}

fn high64(m: u128) -> u64 {
    u64::try_from(m >> 64).expect("the high half of a 128-bit product of two u64")
}

fn to_u64(n: usize) -> u64 {
    u64::try_from(n).expect("a usize fits a u64 on every target built")
}

fn from_u64(n: u64) -> usize {
    usize::try_from(n).expect("a draw below a usize span fits a usize")
}

/// list.zig's g_list_prng; None until seeded.
static PRNG: Mutex<Option<Xoshiro256>> = Mutex::new(None);

/// Seeds the generator (StzEngineListRandomSeed).
pub fn seed(s: u64) {
    *PRNG.lock().unwrap_or_else(PoisonError::into_inner) = Some(Xoshiro256::new(s));
}

/// Runs `f` with the generator, seeding it from the system first if no seed was given.
pub fn with<R>(f: impl FnOnce(&mut Xoshiro256) -> R) -> R {
    let mut g = PRNG.lock().unwrap_or_else(PoisonError::into_inner);
    let prng = g.get_or_insert_with(|| {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(0x5354_5a4c_4953_5452);
        Xoshiro256::new(h.finish())
    });
    f(prng)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Zig's own test "sequence" (std/Random/Xoshiro256.zig): the first six outputs of init(0)
    #[test]
    fn zig_xoshiro256_sequence() {
        let mut r = Xoshiro256::new(0);
        let want: [u64; 6] = [
            0x5317_5d61_490b_23df,
            0x61da_6f3d_c380_d507,
            0x5c0f_df91_ec9a_7bfc,
            0x02ee_bf8c_3bbe_5e1a,
            0x7eca_04eb_af4a_5eea,
            0x0543_c377_57f0_8d9a,
        ];
        for w in want {
            assert_eq!(r.next(), w);
        }
        let mut d = Xoshiro256::new(7);
        for _ in 0..100 {
            assert!(d.int_range_at_most(0, 5) <= 5);
        }
    }
}
