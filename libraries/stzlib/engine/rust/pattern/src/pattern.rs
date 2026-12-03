//! Pattern detection on texts, counted in BYTES: palindromes, the shortest period a text repeats with, prefix and
//! suffix tests, occurrences that do not overlap, and the longest common prefix and suffix of two texts.
//!
//! Ported from `engine/src/pattern.zig` and `ring_bridge_pattern.zig` at stzlib 9f08c4dec, function for function: the
//! nine functions the bridge registers, under their Zig names, with the Zig loops in the Zig order. Not ported:
//! pattern.zig's five functions on lists of numbers (`is_arithmetic_seq`, `arithmetic_diff`, `is_geometric_seq`,
//! `geometric_ratio`, `is_constant_seq`), exported to C but registered under no name, so no Haro program reaches them;
//! and its file-level `pattern_buf` and `pattern_len`, which nothing reads.
//!
//! One divergence: `extract_repeat` answers the repeating unit whole; the Zig bridge copies it into a buffer of 1,024
//! bytes and cuts a longer one there (`MAX_PATTERN_LEN`).

/// A count of bytes as the i32 Zig answers (`@intCast`); a text past 2^31 bytes stops there, as it does in Zig.
fn count(n: usize) -> i32 {
    i32::try_from(n).expect("a count of bytes past the largest i32")
}

/// 1 when the text's bytes read the same from either end; the empty text and a text of one byte are palindromes.
pub fn is_palindrome(data: &[u8]) -> i32 {
    let len = data.len();
    if len <= 1 {
        return 1;
    }
    let mut i: usize = 0;
    let mut j: usize = len - 1;
    while i < j {
        if data[i] != data[j] {
            return 0;
        }
        i += 1;
        j -= 1;
    }
    1
}

/// The shortest period p, up to half the length, with byte i equal to byte i mod p for every i; the length when
/// there is none; 0 for the empty text. A text need not hold a whole number of periods ("abababa" has period 2).
pub fn find_repeat_len(data: &[u8]) -> i32 {
    let len = data.len();
    if len == 0 {
        return 0;
    }
    let mut period: usize = 1;
    while period <= len / 2 {
        let mut matches = true;
        for i in 0..len {
            if data[i] != data[i % period] {
                matches = false;
                break;
            }
        }
        if matches {
            return count(period);
        }
        period += 1;
    }
    count(len)
}

/// The length divided by the period, rounded down; 1 for a text with no shorter period, 0 for the empty text.
pub fn count_repeats(data: &[u8]) -> i32 {
    let len = data.len();
    if len == 0 {
        return 0;
    }
    let period = usize::try_from(find_repeat_len(data)).expect("a period is never negative");
    if period == len {
        return 1;
    }
    count(len / period)
}

/// The text's first period, whole.
pub fn extract_repeat(data: &[u8]) -> Vec<u8> {
    if data.is_empty() {
        return Vec::new();
    }
    let period = usize::try_from(find_repeat_len(data)).expect("a period is never negative");
    data[..period].to_vec()
}

/// 1 when `src` starts with `pat`; 0 for an empty `pat` or one longer than `src`.
pub fn has_prefix_pattern(src: &[u8], pat: &[u8]) -> i32 {
    if pat.is_empty() || pat.len() > src.len() {
        return 0;
    }
    if src[..pat.len()] == *pat { 1 } else { 0 }
}

/// 1 when `src` ends with `pat`; 0 for an empty `pat` or one longer than `src`.
pub fn has_suffix_pattern(src: &[u8], pat: &[u8]) -> i32 {
    if pat.is_empty() || pat.len() > src.len() {
        return 0;
    }
    if src[src.len() - pat.len()..] == *pat { 1 } else { 0 }
}

/// The occurrences of `pat` in `src` that do not overlap, found from the left; 0 for an empty `pat`.
pub fn count_pattern_occurrences(src: &[u8], pat: &[u8]) -> i32 {
    let src_len = src.len();
    let pat_len = pat.len();
    if pat_len == 0 || pat_len > src_len {
        return 0;
    }
    let mut n: i32 = 0;
    let mut pos: usize = 0;
    while pos + pat_len <= src_len {
        if src[pos..pos + pat_len] == *pat {
            n += 1;
            pos += pat_len - 1;
        }
        pos += 1;
    }
    n
}

/// The bytes `a` and `b` share from their start.
pub fn longest_common_prefix(a: &[u8], b: &[u8]) -> i32 {
    let min_len = a.len().min(b.len());
    for i in 0..min_len {
        if a[i] != b[i] {
            return count(i);
        }
    }
    count(min_len)
}

/// The bytes `a` and `b` share at their end.
pub fn longest_common_suffix(a: &[u8], b: &[u8]) -> i32 {
    let min_len = a.len().min(b.len());
    for i in 0..min_len {
        if a[a.len() - 1 - i] != b[b.len() - 1 - i] {
            return count(i);
        }
    }
    count(min_len)
}
