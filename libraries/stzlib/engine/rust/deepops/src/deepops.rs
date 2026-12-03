//! Deep operations on a simulated nested structure: one nesting of the process, of at most 16 levels of at most 64
//! elements, read across its levels (flatten, the element at a flat position, find).
//!
//! Ported from `engine/src/deepops.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_deepops.zig`, whose reading of the sizes text is `set_nesting` here: the text is split on commas, and
//! each part is read as its digits alone (`parseI32`), an empty part as 0, a comma at the end adding no part. Level i
//! then holds min(size, 64) elements of value i * 100 + j, and the nesting has min(depth, number of sizes, 16) levels.
//!
//! Three differences from the Zig, each a divergence in the batch's report; in each the Zig stops the host process
//! (ReleaseSafe), and here the call is refused or answered, and a refused call leaves the nesting as it was:
//!
//! * a negative depth is refused. deepops.zig casts it to `usize` with `@intCast`;
//! * a size past the largest i32 is refused (an overflow in reading its digits, the Zig arithmetic, checked). The Zig
//!   reads the sizes into the nesting's arrays as it goes, so here every size is read before anything changes;
//! * more than 16 sizes are read, and the first 16 make the nesting, as the bound of 16 levels reads them. The Zig
//!   bridge writes the sizes into an array of 16 and indexes it at 17.
//!
//! The Zig's process-wide nesting (`var` at file level) is a static `Mutex`, taken back when poisoned.

use std::sync::{Mutex, MutexGuard};

const MAX_DEPTH: usize = 16;
const MAX_ELEMENTS_PER_LEVEL: usize = 64;

struct Nesting {
    depth: usize,
    level_sizes: [usize; MAX_DEPTH],
    /// level i, element j: i * 100 + j, written by set_nesting
    level_data: [[i32; MAX_ELEMENTS_PER_LEVEL]; MAX_DEPTH],
}

static NESTING: Mutex<Nesting> = Mutex::new(Nesting {
    depth: 0,
    level_sizes: [0; MAX_DEPTH],
    level_data: [[0; MAX_ELEMENTS_PER_LEVEL]; MAX_DEPTH],
});

fn nesting() -> MutexGuard<'static, Nesting> {
    // Nothing here panics while the nesting is held; were it to, it is taken back rather than refused for good.
    NESTING.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The bridge's `parseI32`: the digits of `s` read as a decimal number, every other byte skipped. The Zig arithmetic,
/// `val * 10 + digit` in i32, checked: a number past the largest i32 is refused.
fn parse_i32(s: &[u8]) -> Result<i32, String> {
    let mut val: i32 = 0;
    for &c in s {
        if c.is_ascii_digit() {
            val = val
                .checked_mul(10)
                .and_then(|v| v.checked_add(i32::from(c - b'0')))
                .ok_or_else(|| String::from("a size passes the largest 32-bit integer"))?;
        }
    }
    Ok(val)
}

/// The bridge's reading of the sizes text: the parts between commas, the last one only when it is not empty.
fn read_sizes(text: &[u8]) -> Result<Vec<i32>, String> {
    let mut sizes: Vec<i32> = Vec::new();
    let mut start: usize = 0;
    for (i, &b) in text.iter().enumerate() {
        if b == b',' {
            sizes.push(parse_i32(&text[start..i])?);
            start = i + 1;
        }
    }
    if start < text.len() {
        sizes.push(parse_i32(&text[start..])?);
    }
    Ok(sizes)
}

/// `stz_deep_set_nesting`, from the bridge's two arguments: the depth and the sizes text.
pub fn set_nesting(depth: i32, sizes_text: &[u8]) -> Result<(), String> {
    let sizes = read_sizes(sizes_text)?;
    let count = i32::try_from(sizes.len()).unwrap_or(i32::MAX);
    let bound = i32::try_from(MAX_DEPTH).unwrap_or(i32::MAX);
    let d = usize::try_from(depth.min(bound)).map_err(|_| format!("the depth {depth} is below 0"))?;
    // count is at least 0, so min(count, 16) is a usize
    let c = usize::try_from(count.min(bound)).unwrap_or(0);
    let actual = d.min(c);
    // each size read is at least 0 (parse_i32 reads digits only), and at most 64 once bounded
    let per_level = i32::try_from(MAX_ELEMENTS_PER_LEVEL).unwrap_or(i32::MAX);
    let mut bounded = [0usize; MAX_DEPTH];
    for i in 0..actual {
        bounded[i] = usize::try_from(sizes[i].min(per_level)).map_err(|_| format!("the size {} is below 0", sizes[i]))?;
    }
    let mut n = nesting();
    n.depth = actual;
    n.level_sizes = [0; MAX_DEPTH];
    let mut iv: i32 = 0;
    for i in 0..actual {
        let sz = bounded[i];
        n.level_sizes[i] = sz;
        // populate with synthetic values
        let mut jv: i32 = 0;
        for j in 0..sz {
            n.level_data[i][j] = iv * 100 + jv;
            jv += 1;
        }
        iv += 1;
    }
    Ok(())
}

pub fn total_elements() -> i32 {
    let n = nesting();
    let mut total: usize = 0;
    for i in 0..n.depth {
        total += n.level_sizes[i];
    }
    // at most 16 levels of 64, so it always fits
    i32::try_from(total).unwrap_or(i32::MAX)
}

pub fn element_at_flat(flat_idx: i32) -> i32 {
    let Ok(mut remaining) = usize::try_from(flat_idx) else { return -1 };
    let n = nesting();
    for level in 0..n.depth {
        if remaining < n.level_sizes[level] {
            return n.level_data[level][remaining];
        }
        remaining -= n.level_sizes[level];
    }
    -1
}

pub fn depth() -> i32 {
    // at most 16
    i32::try_from(nesting().depth).unwrap_or(i32::MAX)
}

/// The number of elements written when the nesting is flattened (the bridge answers the count, not the elements).
pub fn flatten() -> i32 {
    let n = nesting();
    let mut out: Vec<i32> = Vec::new();
    for level in 0..n.depth {
        for j in 0..n.level_sizes[level] {
            out.push(n.level_data[level][j]);
        }
    }
    // at most 16 levels of 64, so it always fits
    i32::try_from(out.len()).unwrap_or(i32::MAX)
}

/// How many elements equal `value` (the bridge answers the count, not their flat positions).
pub fn find(value: i32) -> i32 {
    let n = nesting();
    let mut results: Vec<usize> = Vec::new();
    let mut flat_idx: usize = 0;
    for level in 0..n.depth {
        for j in 0..n.level_sizes[level] {
            if n.level_data[level][j] == value {
                results.push(flat_idx);
            }
            flat_idx += 1;
        }
    }
    // at most 16 levels of 64, so it always fits
    i32::try_from(results.len()).unwrap_or(i32::MAX)
}

pub fn clear() {
    let mut n = nesting();
    n.depth = 0;
    n.level_sizes = [0; MAX_DEPTH];
}

#[cfg(test)]
mod tests {
    use super::*;

    // The five test blocks of deepops.zig. The nesting is one for the process, so they run as one test, in order.
    #[test]
    fn the_test_blocks_of_deepops_zig() {
        clear();
        set_nesting(3, b"3,2,4").unwrap();
        assert_eq!(depth(), 3);
        assert_eq!(total_elements(), 9);
        clear();

        set_nesting(2, b"2,3").unwrap();
        assert_eq!(flatten(), 5);
        assert_eq!(element_at_flat(0), 0);
        assert_eq!(element_at_flat(1), 1);
        assert_eq!(element_at_flat(2), 100);
        assert_eq!(element_at_flat(99), -1);
        clear();

        set_nesting(2, b"3,3").unwrap();
        assert_eq!(find(101), 1);
        clear();

        set_nesting(1, b"5").unwrap();
        clear();
        assert_eq!(depth(), 0);
        assert_eq!(total_elements(), 0);

        // the reading of the sizes, and the divergences
        set_nesting(3, b" 1, x2 ,-3").unwrap();
        assert_eq!(total_elements(), 6);
        set_nesting(2, b"3,").unwrap();
        assert_eq!(depth(), 1);
        assert!(set_nesting(-1, b"3").is_err());
        assert!(set_nesting(1, b"3000000000").is_err());
        assert_eq!(depth(), 1);
        set_nesting(20, b"1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1,1").unwrap();
        assert_eq!(depth(), 16);
        assert_eq!(element_at_flat(15), 1500);
        clear();
    }
}
