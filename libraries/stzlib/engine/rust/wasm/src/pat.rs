//! The pattern group: stz_wasm_entry.zig's five wrappers, and the fourteen C-ABI functions pattern.zig exports of its
//! own. The byte patterns are the committed Rust port's (engine/rust/pattern/src/pattern.rs); the five tests on lists
//! of numbers, which that port leaves out (Haro registers no name for them), are pattern.zig's, carried here.

use crate::mem;
use crate::pattern_port as p;

/// extract_repeat writes at most this many bytes of the repeating unit (pattern.zig's MAX_PATTERN_LEN).
const MAX_PATTERN_LEN: usize = 1024;

/// pattern.zig's is_arithmetic_seq: each difference within 1e-9 of the first.
fn is_arithmetic_seq(v: *const f64, count: usize) -> i32 {
    if count <= 2 {
        return 1;
    }
    let diff = mem::f64_at(v, 1) - mem::f64_at(v, 0);
    for i in 2..count {
        if (mem::f64_at(v, i) - mem::f64_at(v, i - 1) - diff).abs() > 1e-9 {
            return 0;
        }
    }
    1
}

fn arithmetic_diff(v: *const f64, count: usize) -> f64 {
    if count < 2 {
        return 0.0;
    }
    mem::f64_at(v, 1) - mem::f64_at(v, 0)
}

/// pattern.zig's is_geometric_seq: each ratio within 1e-9 of the first; a zero before the last ends it with 0.
fn is_geometric_seq(v: *const f64, count: usize) -> i32 {
    if count <= 2 {
        return 1;
    }
    if mem::f64_at(v, 0) == 0.0 {
        return 0;
    }
    let ratio = mem::f64_at(v, 1) / mem::f64_at(v, 0);
    for i in 2..count {
        if mem::f64_at(v, i - 1) == 0.0 {
            return 0;
        }
        if (mem::f64_at(v, i) / mem::f64_at(v, i - 1) - ratio).abs() > 1e-9 {
            return 0;
        }
    }
    1
}

fn geometric_ratio(v: *const f64, count: usize) -> f64 {
    if count < 2 || mem::f64_at(v, 0) == 0.0 {
        return 0.0;
    }
    mem::f64_at(v, 1) / mem::f64_at(v, 0)
}

fn is_constant_seq(v: *const f64, count: usize) -> i32 {
    if count <= 1 {
        return 1;
    }
    for i in 1..count {
        if (mem::f64_at(v, i) - mem::f64_at(v, 0)).abs() > 1e-9 {
            return 0;
        }
    }
    1
}

// ---- stz_wasm_entry.zig's wrappers -----------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn stz_is_palindrome(ptr: u32, len: usize) -> i32 {
    p::is_palindrome(mem::bytes(mem::at(ptr), len))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_is_arithmetic(ptr: u32, len: usize) -> i32 {
    is_arithmetic_seq(mem::at(ptr), len)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_arith_diff(ptr: u32, len: usize) -> f64 {
    arithmetic_diff(mem::at(ptr), len)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_is_geometric(ptr: u32, len: usize) -> i32 {
    is_geometric_seq(mem::at(ptr), len)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_geo_ratio(ptr: u32, len: usize) -> f64 {
    geometric_ratio(mem::at(ptr), len)
}

// ---- pattern.zig's own exports ---------------------------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_is_palindrome(ptr: *const u8, len: usize) -> i32 {
    p::is_palindrome(mem::bytes(ptr, len))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_repeat_len(ptr: *const u8, len: usize) -> i32 {
    p::find_repeat_len(mem::bytes(ptr, len))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_repeat_count(ptr: *const u8, len: usize) -> i32 {
    p::count_repeats(mem::bytes(ptr, len))
}

/// The repeating unit written at `out` (at most 1,024 bytes, as pattern.zig copies it); its length.
#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_extract_repeat(ptr: *const u8, len: usize, out: *mut u8) -> i32 {
    let unit = p::extract_repeat(mem::bytes(ptr, len));
    let n = unit.len().min(MAX_PATTERN_LEN);
    mem::write_bytes(out, &unit[..n]);
    i32::try_from(n).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_has_prefix(s: *const u8, sl: usize, pat: *const u8, pl: usize) -> i32 {
    p::has_prefix_pattern(mem::bytes(s, sl), mem::bytes(pat, pl))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_has_suffix(s: *const u8, sl: usize, pat: *const u8, pl: usize) -> i32 {
    p::has_suffix_pattern(mem::bytes(s, sl), mem::bytes(pat, pl))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_is_arith(v: *const f64, c: usize) -> i32 {
    is_arithmetic_seq(v, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_arith_diff(v: *const f64, c: usize) -> f64 {
    arithmetic_diff(v, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_is_geo(v: *const f64, c: usize) -> i32 {
    is_geometric_seq(v, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_geo_ratio(v: *const f64, c: usize) -> f64 {
    geometric_ratio(v, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_is_const(v: *const f64, c: usize) -> i32 {
    is_constant_seq(v, c)
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_count_occ(s: *const u8, sl: usize, pat: *const u8, pl: usize) -> i32 {
    p::count_pattern_occurrences(mem::bytes(s, sl), mem::bytes(pat, pl))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_lcp(a: *const u8, al: usize, b: *const u8, bl: usize) -> i32 {
    p::longest_common_prefix(mem::bytes(a, al), mem::bytes(b, bl))
}

#[unsafe(no_mangle)]
pub extern "C" fn stz_pattern_lcs(a: *const u8, al: usize, b: *const u8, bl: usize) -> i32 {
    p::longest_common_suffix(mem::bytes(a, al), mem::bytes(b, bl))
}

#[cfg(test)]
mod tests {
    #[test]
    fn sequences_as_pattern_zig_reads_them() {
        let a = [2.0_f64, 5.0, 8.0, 11.0];
        assert_eq!((super::is_arithmetic_seq(a.as_ptr(), 4), super::arithmetic_diff(a.as_ptr(), 4)), (1, 3.0));
        let g = [3.0_f64, 6.0, 12.0, 24.0];
        assert_eq!((super::is_geometric_seq(g.as_ptr(), 4), super::geometric_ratio(g.as_ptr(), 4)), (1, 2.0));
        let z = [1.0_f64, 0.0, 0.0];
        assert_eq!(super::is_geometric_seq(z.as_ptr(), 3), 0);
        let c = [7.0_f64, 7.0, 7.0];
        assert_eq!(super::is_constant_seq(c.as_ptr(), 3), 1);
        assert_eq!(super::is_arithmetic_seq(a.as_ptr(), 2), 1);
    }
}
