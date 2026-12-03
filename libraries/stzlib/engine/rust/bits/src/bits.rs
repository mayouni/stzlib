//! Bit queries, manipulation, extract and deposit, byte-level counts, binary strings.
//!
//! The twin of `engine/src/bits.zig` (stzlib 9f08c4dec), function for function and in the same order, carried from
//! the October 2026 proof of concept (substrate-poc, `rust/bits/src/bits.rs`, written against 1719303b8; the Zig file
//! is the same at 9f08c4dec). Zig's builtins are methods of `u64` here: `@popCount` is `count_ones`, `@clz`
//! `leading_zeros`, `@ctz` `trailing_zeros` (both answer 64 for zero, as Zig's do), `@bitReverse` `reverse_bits`,
//! `@byteSwap` `swap_bytes`, `std.math.rotl` and `rotr` `rotate_left` and `rotate_right`. The byte-level functions take
//! the bytes Haro lends for the call, where the Zig ones take a pointer and a length.
//!
//! Two changes from the proof of concept: no `as` narrows a number (a checked `try_from` does, whose failure would be
//! a panic, as Zig's `@intCast` is checked in ReleaseSafe), and a 64-bit word is answered through `word` (below), so
//! an answer from 2^63 crosses the seam exactly or is refused.

use stz_seam::{Answer, Args, Refusal};

// ---- bit queries -------------------------------------------------------------------------------------------------------

pub fn popcount(val: u64) -> u32 {
    val.count_ones()
}

pub fn leading_zeros(val: u64) -> u32 {
    val.leading_zeros()
}

pub fn trailing_zeros(val: u64) -> u32 {
    val.trailing_zeros()
}

pub fn parity(val: u64) -> u32 {
    val.count_ones() % 2
}

pub fn test(val: u64, bit: u32) -> i32 {
    if bit >= 64 {
        return -1;
    }
    let mask = 1u64 << bit;
    if val & mask != 0 { 1 } else { 0 }
}

pub fn highest_set(val: u64) -> i32 {
    if val == 0 {
        return -1;
    }
    i32::try_from(63 - val.leading_zeros()).expect("a bit position is below 64")
}

pub fn lowest_set(val: u64) -> i32 {
    if val == 0 {
        return -1;
    }
    i32::try_from(val.trailing_zeros()).expect("a bit position is below 64")
}

// ---- bit manipulation --------------------------------------------------------------------------------------------------

pub fn set(val: u64, bit: u32) -> u64 {
    if bit >= 64 {
        return val;
    }
    val | (1u64 << bit)
}

pub fn clear(val: u64, bit: u32) -> u64 {
    if bit >= 64 {
        return val;
    }
    val & !(1u64 << bit)
}

pub fn toggle(val: u64, bit: u32) -> u64 {
    if bit >= 64 {
        return val;
    }
    val ^ (1u64 << bit)
}

pub fn rotate_left(val: u64, amount: u32) -> u64 {
    val.rotate_left(amount % 64)
}

pub fn rotate_right(val: u64, amount: u32) -> u64 {
    val.rotate_right(amount % 64)
}

pub fn reverse(val: u64) -> u64 {
    val.reverse_bits()
}

pub fn byte_swap(val: u64) -> u64 {
    val.swap_bytes()
}

// ---- bit extract and deposit -------------------------------------------------------------------------------------------

/// The low `count` bits set; all 64 for 64. The Zig file writes this expression twice, inline.
fn low_mask(count: u32) -> u64 {
    if count >= 64 { !0u64 } else { (1u64 << count) - 1 }
}

pub fn extract(val: u64, start: u32, count: u32) -> u64 {
    if start >= 64 || count == 0 {
        return 0;
    }
    let actual_count = count.min(64 - start);
    let mask = low_mask(actual_count);
    (val >> start) & mask
}

pub fn deposit(val: u64, bits_val: u64, start: u32, count: u32) -> u64 {
    if start >= 64 || count == 0 {
        return val;
    }
    let actual_count = count.min(64 - start);
    let mask = low_mask(actual_count);
    let cleared = val & !(mask << start);
    cleared | ((bits_val & mask) << start)
}

// ---- byte-level operations ---------------------------------------------------------------------------------------------

pub fn count_ones_in_bytes(bytes: &[u8]) -> u32 {
    let mut count: u32 = 0;
    for b in bytes {
        count += b.count_ones();
    }
    count
}

pub fn hamming_distance(a: &[u8], b: &[u8]) -> i32 {
    if a.len() != b.len() {
        return -1;
    }
    if a.is_empty() {
        return 0;
    }
    let mut dist: u32 = 0;
    for (x, y) in a.iter().zip(b) {
        dist += (x ^ y).count_ones();
    }
    // Zig's @intCast, checked: past 2^31 - 1 differing bits (256 MB of input) it panics, and the seam refuses
    i32::try_from(dist).expect("the distance fits an i32")
}

// ---- binary strings ----------------------------------------------------------------------------------------------------

/// The 64 characters of `val`, the most significant bit first. The Zig bridge writes them into a 64-byte buffer and
/// answers it; the buffer is exactly the text's size, so nothing is cut.
pub fn to_binary_string(val: u64) -> String {
    let mut out = String::with_capacity(64);
    for i in 0..64u32 {
        let bit_pos = 63 - i;
        out.push(if val & (1u64 << bit_pos) != 0 { '1' } else { '0' });
    }
    out
}

/// At most the first 64 characters are read; a '1' sets its bit, any other byte leaves it clear.
pub fn from_binary_string(s: &[u8]) -> u64 {
    if s.is_empty() {
        return 0;
    }
    let mut result: u64 = 0;
    let actual = s.len().min(64);
    for (i, c) in s[..actual].iter().enumerate() {
        if *c == b'1' {
            let shift = u32::try_from(actual - 1 - i).expect("a shift is below 64");
            result |= 1u64 << shift;
        }
    }
    result
}

// ---- how a 64-bit word crosses the seam ---------------------------------------------------------------------------------

/// A 64-bit word as Haro can hold it, exactly. Up to 2^63 - 1 it is an integer, as every integer answer of the seam
/// is. From 2^63 no integer of Haro holds it, and the word crosses as a double when a double holds it exactly (at most
/// 53 significant bits: a multiple of 2^11), which is the double the Zig bridge answers. Otherwise it is refused: the
/// Zig bridge answers the nearest double, a different number, without a word.
pub fn word(v: u64, a: &Args) -> Result<Answer, Refusal> {
    if let Ok(i) = i64::try_from(v) {
        return Ok(Answer::Int(i));
    }
    if v.trailing_zeros() >= 11 {
        // exact: each half is below 2^32, so each is a double exactly, and so is hi * 2^32; their sum is v, which a
        // double holds (checked above), so the one rounding of the addition changes nothing
        let hi = f64::from(u32::try_from(v >> 32).expect("the high half is below 2^32"));
        let lo = f64::from(u32::try_from(v & 0xFFFF_FFFF).expect("the low half is below 2^32"));
        return Ok(Answer::Num(hi * 4_294_967_296.0 + lo));
    }
    Err(a.refuse(format!(
        "the answer {v} passes the largest integer Haro holds (2^63 - 1), and no double holds it exactly"
    )))
}

// ---- the test blocks of bits.zig, the same values -------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t_popcount() {
        assert_eq!(0, popcount(0));
        assert_eq!(1, popcount(1));
        assert_eq!(64, popcount(!0u64));
        assert_eq!(3, popcount(0b1011));
    }

    #[test]
    fn t_leading_trailing_zeros() {
        assert_eq!(64, leading_zeros(0));
        assert_eq!(63, leading_zeros(1));
        assert_eq!(0, trailing_zeros(1));
        assert_eq!(3, trailing_zeros(8));
    }

    #[test]
    fn t_parity() {
        assert_eq!(0, parity(0));
        assert_eq!(1, parity(1));
        assert_eq!(0, parity(3));
        assert_eq!(1, parity(7));
    }

    #[test]
    fn t_test_highest_lowest() {
        assert_eq!(1, test(0b1010, 1));
        assert_eq!(0, test(0b1010, 0));
        assert_eq!(-1, test(0, 64));
        assert_eq!(3, highest_set(0b1010));
        assert_eq!(1, lowest_set(0b1010));
        assert_eq!(-1, highest_set(0));
    }

    #[test]
    fn t_set_clear_toggle() {
        assert_eq!(0b1011, set(0b1001, 1));
        assert_eq!(0b1000, clear(0b1010, 1));
        assert_eq!(0b1000, toggle(0b1010, 1));
        assert_eq!(0b1011, toggle(0b1001, 1));
    }

    #[test]
    fn t_rotate() {
        assert_eq!(4, rotate_left(1, 2));
        assert_eq!(1, rotate_right(4, 2));
    }

    #[test]
    fn t_reverse_byte_swap() {
        assert_eq!(1u64 << 63, reverse(1));
        assert_eq!(0x0807_0605_0403_0201, byte_swap(0x0102_0304_0506_0708));
    }

    #[test]
    fn t_extract_deposit() {
        assert_eq!(0b101, extract(0b10100, 2, 3));
        assert_eq!(0b11100, deposit(0, 0b111, 2, 3));
        assert_eq!(0, extract(0xFF, 64, 1));
    }

    #[test]
    fn t_count_ones_in_bytes() {
        assert_eq!(12, count_ones_in_bytes(&[0xFF, 0x00, 0x0F]));
    }

    #[test]
    fn t_hamming_distance() {
        assert_eq!(16, hamming_distance(&[0xFF, 0x00], &[0x00, 0xFF]));
        assert_eq!(-1, hamming_distance(&[0xFF, 0x00], &[0xFF]));
    }

    #[test]
    fn t_binary_string_roundtrip() {
        let s = to_binary_string(42);
        assert_eq!(64, s.len());
        assert_eq!(42, from_binary_string(s.as_bytes()));
    }
}
