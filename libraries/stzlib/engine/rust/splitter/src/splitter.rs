//! The splitter group: a text cut by a delimiter, a width, a set of delimiter bytes, lines or words -- ported from
//! `engine/src/splitter.zig` at stzlib 9f08c4dec, function by function. Every split empties the one table of parts of
//! the process and fills it, and answers how many parts it stored; `part_at` and `part_len` read the table by an index
//! from 0, and answer "" and 0 outside it. Widths, lengths and delimiters are BYTES, as splitter.zig cuts them.
//!
//! Differences from the Zig column, each in the group's report:
//! * the table is a `Mutex` of parts, not three `var`s: the same one table for the process, with no `unsafe`;
//! * it holds every part, whole. splitter.zig keeps at most 256 parts of at most 4,096 bytes and drops or cuts the
//!   rest without a word, so a split there answers at most 256;
//! * an index before the table (`part_at(-1)`) answers "" and 0, as one past its end; Zig's `@intCast` of a negative
//!   index to `usize` stops the host.
//!
//! What splitter.zig does that a reader may not expect is kept, for sameness, and named as a finding: `by_str` stops
//! at the first empty field that is not the last (see `by_str`).

use std::sync::{Mutex, MutexGuard};

/// The one table of parts of the process, as splitter.zig's `part_buf`, `part_lens` and `part_count`.
static PARTS: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());

fn table() -> MutexGuard<'static, Vec<Vec<u8>>> {
    // A panic while the table was held (only an allocation can fail inside a split) leaves it as far as it got; the
    // next split empties it, so the table is taken back rather than refused for good.
    PARTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The table emptied, for a new split.
fn fresh() -> MutexGuard<'static, Vec<Vec<u8>>> {
    let mut t = table();
    t.clear();
    t
}

/// A positive i32 as a size (the callers test `> 0` first).
fn size(n: i32) -> usize {
    usize::try_from(n).unwrap_or(0)
}

/// The text between delimiters. As splitter.zig writes it, a delimiter met where a part would START stores the text
/// from 0 when no part is stored yet, else an empty part -- and ends the split. Since a part starts past 0 only after
/// a part is stored, that is: an empty field that is not the last stores "" and drops the rest (`a,,b` answers `a`
/// and ""; `,a` answers ""). Kept for sameness; the finding SPLITTER-EMPTYFIELD-01.
pub fn by_str(src: &[u8], delim: &[u8]) -> usize {
    let mut t = fresh();
    if src.is_empty() {
        return 0;
    }
    if delim.is_empty() {
        t.push(src.to_vec());
        return t.len();
    }
    let (sl, dl) = (src.len(), delim.len());
    let mut start = 0;
    while start <= sl {
        if start + dl <= sl && &src[start..start + dl] == delim {
            // splitter.zig: src[start - (start - k) .. start], which is src[k..start]
            let k = if start > 0 && t.is_empty() { 0 } else { start };
            t.push(src[k..start].to_vec());
            break;
        }
        let mut found = false;
        let mut pos = start;
        while pos + dl <= sl {
            if &src[pos..pos + dl] == delim {
                t.push(src[start..pos].to_vec());
                start = pos + dl;
                found = true;
                break;
            }
            pos += 1;
        }
        if !found {
            t.push(src[start..sl].to_vec());
            break;
        }
    }
    t.len()
}

/// Pieces of `width` bytes, the last one shorter: a width can cut a UTF-8 character in two.
pub fn by_width(src: &[u8], width: i32) -> usize {
    let mut t = fresh();
    if src.is_empty() || width <= 0 {
        return 0;
    }
    let w = size(width);
    let mut pos = 0;
    while pos < src.len() {
        let end = (pos + w).min(src.len());
        t.push(src[pos..end].to_vec());
        pos = end;
    }
    t.len()
}

/// The text between any of the delimiter BYTES, empty parts left out.
pub fn by_any_char(src: &[u8], chars: &[u8]) -> usize {
    let mut t = fresh();
    if src.is_empty() {
        return 0;
    }
    let mut start = 0;
    for i in 0..src.len() {
        if chars.contains(&src[i]) {
            if i > start {
                t.push(src[start..i].to_vec());
            }
            start = i + 1;
        }
    }
    if start < src.len() {
        t.push(src[start..].to_vec());
    }
    t.len()
}

/// The parts, and each delimiter as a part of its own.
pub fn keep_delim(src: &[u8], delim: &[u8]) -> usize {
    let mut t = fresh();
    if src.is_empty() {
        return 0;
    }
    if delim.is_empty() {
        t.push(src.to_vec());
        return t.len();
    }
    let (sl, dl) = (src.len(), delim.len());
    let mut start = 0;
    let mut pos = 0;
    while pos + dl <= sl {
        if &src[pos..pos + dl] == delim {
            if pos > start {
                t.push(src[start..pos].to_vec());
            }
            t.push(delim.to_vec());
            start = pos + dl;
            pos = start.saturating_sub(1);
        }
        pos += 1;
    }
    if start < sl {
        t.push(src[start..sl].to_vec());
    }
    t.len()
}

/// At most `max_parts` parts, the last one holding the rest.
pub fn limit(src: &[u8], delim: &[u8], max_parts: i32) -> usize {
    let mut t = fresh();
    if src.is_empty() || max_parts <= 0 {
        return 0;
    }
    if delim.is_empty() {
        t.push(src.to_vec());
        return t.len();
    }
    let (sl, dl) = (src.len(), delim.len());
    let lim = size(max_parts);
    let mut start = 0;
    let mut pos = 0;
    while pos + dl <= sl && t.len() + 1 < lim {
        if &src[pos..pos + dl] == delim {
            t.push(src[start..pos].to_vec());
            start = pos + dl;
            pos = start.saturating_sub(1);
        }
        pos += 1;
    }
    if start <= sl {
        t.push(src[start..sl].to_vec());
    }
    t.len()
}

/// The text between LFs, a CR before an LF dropped; no part after a final LF.
pub fn lines(src: &[u8]) -> usize {
    let mut t = fresh();
    if src.is_empty() {
        return 0;
    }
    let mut start = 0;
    for i in 0..src.len() {
        if src[i] == b'\n' {
            let end = if i > start && src[i - 1] == b'\r' { i - 1 } else { i };
            t.push(src[start..end].to_vec());
            start = i + 1;
        }
    }
    if start < src.len() {
        t.push(src[start..].to_vec());
    }
    t.len()
}

/// The runs of bytes that are not a space, a tab, an LF or a CR.
pub fn words(src: &[u8]) -> usize {
    let mut t = fresh();
    if src.is_empty() {
        return 0;
    }
    let mut start = 0;
    let mut in_word = false;
    for i in 0..src.len() {
        let is_space = src[i] == b' ' || src[i] == b'\t' || src[i] == b'\n' || src[i] == b'\r';
        if is_space {
            if in_word {
                t.push(src[start..i].to_vec());
                in_word = false;
            }
        } else if !in_word {
            start = i;
            in_word = true;
        }
    }
    if in_word {
        t.push(src[start..].to_vec());
    }
    t.len()
}

/// Part `idx` of the last split, from 0; "" outside the table, before it included.
pub fn part_at(idx: i32) -> Vec<u8> {
    let t = table();
    match usize::try_from(idx) {
        Ok(i) if i < t.len() => t[i].clone(),
        _ => Vec::new(),
    }
}

/// The length in bytes of part `idx`; 0 outside the table, before it included.
pub fn part_len(idx: i32) -> usize {
    let t = table();
    match usize::try_from(idx) {
        Ok(i) if i < t.len() => t[i].len(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // One test, since every split shares the one table of the process.
    #[test]
    fn the_zig_files_tests() {
        assert_eq!(by_width(b"HelloWorld!!", 5), 3);
        assert_eq!(part_at(2), b"!!");
        assert_eq!(by_any_char(b"a,b;c.d", b",;."), 4);
        assert_eq!(part_at(3), b"d");
        assert_eq!(lines(b"line1\nline2\r\nline3"), 3);
        assert_eq!(part_at(1), b"line2");
        assert_eq!(words(b"  hello   world  "), 2);
        assert_eq!(keep_delim(b"a::b::c", b"::"), 5);
        assert_eq!(part_at(1), b"::");
        assert_eq!(limit(b"a,b,c,d,e", b",", 3), 3);
        assert_eq!(part_at(2), b"c,d,e");
        assert_eq!(by_str(b"a,,b", b","), 2);
        assert_eq!(part_at(1), b"");
        assert_eq!(part_len(-1), 0);
    }
}
