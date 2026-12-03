//! Section merge: one store of the process holds up to 256 sections (start, end, both included); merge joins the
//! overlapping or touching ones into ranges that do not overlap.
//!
//! Ported from `engine/src/sectmerge.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_sectmerge.zig`: the same slots, the same insertion sort by start, the same merge (a section joins the
//! range before it when its start is at or before that range's end), the same pairwise overlap test. The bridge answers
//! the number of merged ranges, not the ranges.
//!
//! One difference from the Zig, a divergence in the batch's report: a total span past the largest i64 -- a range whose
//! end - start overflows, or a sum of spans that does -- is refused, where sectmerge.zig's arithmetic overflows and
//! stops the host process (ReleaseSafe). The arithmetic is the Zig's, checked.
//!
//! The Zig's process-wide store (`var` at file level) is a static `Mutex`, taken back when poisoned.

use std::sync::{Mutex, MutexGuard};

const MAX_SECTIONS: usize = 256;

#[derive(Clone, Copy)]
struct Section {
    start: i64,
    end: i64,
    active: bool,
}

const FREE: Section = Section { start: 0, end: 0, active: false };

struct Store {
    sections: [Section; MAX_SECTIONS],
    section_count: usize,
}

static STORE: Mutex<Store> = Mutex::new(Store { sections: [FREE; MAX_SECTIONS], section_count: 0 });

fn store() -> MutexGuard<'static, Store> {
    // Nothing here panics while the store is held; were it to, it is taken back rather than refused for good.
    STORE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn add(start: i64, end: i64) -> i32 {
    let mut s = store();
    if s.section_count >= MAX_SECTIONS {
        return -1;
    }
    for i in 0..MAX_SECTIONS {
        if !s.sections[i].active {
            s.sections[i] = Section { start, end, active: true };
            s.section_count += 1;
            // a slot is below MAX_SECTIONS (256), so it always fits
            return i32::try_from(i).unwrap_or(-1);
        }
    }
    -1
}

pub fn count() -> i32 {
    // at most MAX_SECTIONS (256)
    i32::try_from(store().section_count).unwrap_or(i32::MAX)
}

/// `stz_sm_merge`: the merged ranges, as (starts, ends), from the active sections sorted by start.
fn merged(s: &Store) -> (Vec<i64>, Vec<i64>) {
    // collect active sections
    let mut buf_starts: Vec<i64> = Vec::new();
    let mut buf_ends: Vec<i64> = Vec::new();
    for sec in &s.sections {
        if sec.active {
            buf_starts.push(sec.start);
            buf_ends.push(sec.end);
        }
    }
    let n = buf_starts.len();
    let mut out_starts: Vec<i64> = Vec::new();
    let mut out_ends: Vec<i64> = Vec::new();
    if n == 0 {
        return (out_starts, out_ends);
    }
    // sort by start (insertion sort)
    for j in 1..n {
        let ks = buf_starts[j];
        let ke = buf_ends[j];
        let mut k = j;
        while k > 0 && buf_starts[k - 1] > ks {
            buf_starts[k] = buf_starts[k - 1];
            buf_ends[k] = buf_ends[k - 1];
            k -= 1;
        }
        buf_starts[k] = ks;
        buf_ends[k] = ke;
    }
    // merge overlapping
    out_starts.push(buf_starts[0]);
    out_ends.push(buf_ends[0]);
    let mut m: usize = 0;
    for i in 1..n {
        if buf_starts[i] <= out_ends[m] {
            out_ends[m] = out_ends[m].max(buf_ends[i]);
        } else {
            m += 1;
            out_starts.push(buf_starts[i]);
            out_ends.push(buf_ends[i]);
        }
    }
    (out_starts, out_ends)
}

pub fn merge() -> i32 {
    let (starts, _) = merged(&store());
    // at most MAX_SECTIONS (256) ranges
    i32::try_from(starts.len()).unwrap_or(i32::MAX)
}

pub fn contains(point: i64) -> i32 {
    let s = store();
    for sec in &s.sections {
        if sec.active && point >= sec.start && point <= sec.end {
            return 1;
        }
    }
    0
}

/// The sum of end - start over the merged ranges; refused when a difference or the sum passes i64's range.
pub fn total_span() -> Result<i64, String> {
    let (starts, ends) = merged(&store());
    let mut total: i64 = 0;
    for i in 0..starts.len() {
        let span = ends[i].checked_sub(starts[i]).ok_or_else(|| {
            format!("the span of the range [{}, {}] passes the largest 64-bit integer", starts[i], ends[i])
        })?;
        total = total.checked_add(span).ok_or_else(|| String::from("the total span passes the largest 64-bit integer"))?;
    }
    Ok(total)
}

pub fn overlap_count() -> i32 {
    let s = store();
    let mut overlaps: i32 = 0;
    let mut indices: Vec<usize> = Vec::new();
    for i in 0..MAX_SECTIONS {
        if s.sections[i].active {
            indices.push(i);
        }
    }
    let n = indices.len();
    for i in 0..n {
        for j in (i + 1)..n {
            let a = &s.sections[indices[i]];
            let b = &s.sections[indices[j]];
            if a.start <= b.end && b.start <= a.end {
                overlaps += 1;
            }
        }
    }
    overlaps
}

pub fn clear() {
    let mut s = store();
    for sec in s.sections.iter_mut() {
        sec.active = false;
    }
    s.section_count = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    // The six test blocks of sectmerge.zig. The store is one for the process, so they run as one test, in order.
    #[test]
    fn the_test_blocks_of_sectmerge_zig() {
        clear();
        add(0, 10);
        add(5, 15);
        assert_eq!(count(), 2);
        clear();

        add(0, 10);
        add(5, 15);
        add(20, 30);
        let (starts, ends) = merged(&store());
        assert_eq!(starts, vec![0, 20]);
        assert_eq!(ends, vec![15, 30]);
        assert_eq!(merge(), 2);
        clear();

        add(10, 20);
        assert_eq!(contains(15), 1);
        assert_eq!(contains(25), 0);
        clear();

        add(0, 10);
        add(5, 15);
        assert_eq!(total_span(), Ok(15));
        clear();

        add(0, 10);
        add(5, 15);
        add(20, 30);
        assert_eq!(overlap_count(), 1);
        clear();

        add(0, 10);
        clear();
        assert_eq!(count(), 0);

        // the divergence
        add(i64::MIN, i64::MAX);
        assert!(total_span().is_err());
        clear();
        add(i64::MIN, -1);
        assert_eq!(total_span(), Ok(i64::MAX));
        clear();
    }
}
