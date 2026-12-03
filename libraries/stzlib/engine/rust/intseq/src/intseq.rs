//! An integer sequence: a flat run of i64 values built in one pass and read through a handle, so a caller producing a
//! long numeric sequence never pays the host language's per-item append.
//!
//! Ported from `engine/src/intseq.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_intseq.zig`. The bridge reads a sequence with `getHandle`, so the null handle 0 is "no sequence": every
//! read takes `Option<&IntSeq>` and answers 0 for None, as intseq.zig answers a null pointer. The arithmetic of
//! create_cycle is the Zig's, with overflow checks: a running value, an index sum or a total that passes i64 panics,
//! and the seam refuses the call (ReleaseSafe stops the host).
//!
//! Differences from the Zig, each a divergence in the batch's report:
//!
//! * the count is an integer: a fraction or NaN is refused at the seam. The bridge reads it as a double, maps a value
//!   below 1 to 0 (kept here: a count below 1 builds an empty sequence) and truncates a fraction;
//! * free releases the handle, so a freed sequence's handle is refused afterwards. The Zig bridge frees the object
//!   through `getHandle` without releasing the slot, so the handle still names the freed memory there.

/// A sequence of i64 values, fixed once built.
pub struct IntSeq {
    items: Vec<i64>,
}

impl IntSeq {
    /// The values, for the list answer.
    pub fn items(&self) -> &[i64] {
        &self.items
    }
}

/// Zig's `@floatFromInt` of an i64, the nearest double: the high half times 2^32 is exact in a double, and the one
/// addition rounds once, so no `as` is needed.
pub fn to_f64(n: i64) -> f64 {
    let hi = i32::try_from(n >> 32).unwrap_or(0);
    let lo = u32::try_from(n & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

const WHEN_YOU_REACH: i32 = 1;
const AFTER_YOU_SKIP: i32 = 2;

/// `stz_intseq_create_cycle`, with the bridge's count: below 1 is 0. None when the values' memory cannot be had, as
/// the Zig answers null when its allocation fails.
pub fn create_cycle(start: i64, step_val: i64, cycle_param: i64, restart: i64, count: i64, mode: i32) -> Option<IntSeq> {
    let n_items = if count < 1 { 0 } else { usize::try_from(count).ok()? };
    let mut items: Vec<i64> = Vec::new();
    items.try_reserve_exact(n_items).ok()?;
    if n_items == 0 {
        return Some(IntSeq { items });
    }
    let mut n: i64 = start;
    if mode == WHEN_YOU_REACH {
        let mut idx: i64 = 0;
        for _ in 0..n_items {
            // index-based reset: i + start equals cycle_param (Ring is 1-based)
            if cycle_param != 0 && (idx + start) == cycle_param {
                n = restart;
            }
            items.push(n);
            n += step_val;
            if cycle_param != 0 && n == cycle_param {
                n = restart;
            }
            idx += 1;
        }
    } else if mode == AFTER_YOU_SKIP {
        let cycle_len: i64 = cycle_param + 1;
        let mut idx: i64 = 0;
        for _ in 0..n_items {
            if cycle_len > 0 && (idx + start) % cycle_len == 0 {
                n = restart;
            }
            items.push(n);
            n += step_val;
            if cycle_len > 0 && n == cycle_len {
                n = restart;
            }
            idx += 1;
        }
    } else {
        // mode 0 or unknown: zeros
        items.resize(n_items, 0);
    }
    Some(IntSeq { items })
}

pub fn len(s: Option<&IntSeq>) -> usize {
    s.map_or(0, |s| s.items.len())
}

pub fn at(s: Option<&IntSeq>, index: usize) -> i64 {
    s.and_then(|s| s.items.get(index).copied()).unwrap_or(0)
}

pub fn first(s: Option<&IntSeq>) -> i64 {
    s.and_then(|s| s.items.first().copied()).unwrap_or(0)
}

pub fn last(s: Option<&IntSeq>) -> i64 {
    s.and_then(|s| s.items.last().copied()).unwrap_or(0)
}

pub fn sum(s: Option<&IntSeq>) -> i64 {
    let Some(s) = s else { return 0 };
    let mut acc: i64 = 0;
    for &x in &s.items {
        acc += x;
    }
    acc
}

pub fn min(s: Option<&IntSeq>) -> i64 {
    let Some(s) = s else { return 0 };
    let Some(&first) = s.items.first() else { return 0 };
    let mut m = first;
    for &x in &s.items[1..] {
        if x < m {
            m = x;
        }
    }
    m
}

pub fn max(s: Option<&IntSeq>) -> i64 {
    let Some(s) = s else { return 0 };
    let Some(&first) = s.items.first() else { return 0 };
    let mut m = first;
    for &x in &s.items[1..] {
        if x > m {
            m = x;
        }
    }
    m
}

pub fn count_value(s: Option<&IntSeq>, value: i64) -> usize {
    s.map_or(0, |s| s.items.iter().filter(|&&x| x == value).count())
}

/// Frees the sequence; answers 1 whatever the handle named, as the bridge does.
pub fn free(s: Option<IntSeq>) -> i32 {
    drop(s);
    1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(s: &IntSeq) -> Vec<i64> {
        s.items.clone()
    }

    // The three test blocks of intseq.zig, and the second as intseq.zig's loop computes it.
    #[test]
    fn the_test_blocks_of_intseq_zig() {
        let a = create_cycle(1, 1, 4, 1, 10, 1).unwrap();
        assert_eq!(items(&a), vec![1, 2, 3, 1, 2, 3, 1, 2, 3, 1]);

        // the block expects first = 0; the loop gives 1 (reported as a finding)
        let b = create_cycle(1, 1, 4, 0, 8, 2).unwrap();
        assert_eq!(len(Some(&b)), 8);
        assert_eq!(items(&b), vec![1, 2, 3, 4, 0, 1, 2, 3]);

        let c = create_cycle(1, 1, 4, 1, 9, 1).unwrap();
        assert_eq!(sum(Some(&c)), 18);
        assert_eq!(min(Some(&c)), 1);
        assert_eq!(max(Some(&c)), 3);

        assert_eq!(items(&create_cycle(3, 1, 5, 3, 6, 1).unwrap()), vec![3, 4, 3, 4, 3, 4]);
        assert_eq!(items(&create_cycle(0, 1, 2, 0, 7, 2).unwrap()), vec![0, 1, 2, 0, 1, 2, 0]);
        assert_eq!(items(&create_cycle(5, 1, 0, 0, 3, 0).unwrap()), vec![0, 0, 0]);
        assert_eq!(len(create_cycle(1, 1, 0, 0, -3, 1).as_ref()), 0);
        assert_eq!(at(None, 0), 0);
        assert_eq!(to_f64(9_007_199_254_740_993), 9_007_199_254_740_992.0);
        assert_eq!(to_f64(-5), -5.0);
    }
}
