//! Named integer sequences -- up to 32 at once, each stepping, repeating between bounds or bouncing between them --
//! and the counter fill that builds a list of cycled values in one call. Ported from `engine/src/sequence.zig` and
//! `ring_bridge_sequence.zig` at stzlib 9f08c4dec, function for function.
//!
//! As in Zig: the table of 32 sequences is the process's own; a sequence is found by its name, the first one in
//! the table when two share it; create answers the slot it took (0 to 31), or -1 when all 32 are taken; a mode above 2
//! is read as 2 (bounce); a name nobody created answers 0 to next, current, iteration and set_bounds, and reset and
//! destroy answer 1 whatever they found, as the bridge answers them.
//!
//! Differences from the Zig column, recorded in batch 4's report:
//! * a name is kept whole: Zig keeps its first 64 bytes and then compares the whole name given, so a sequence named
//!   with more than 64 bytes is made (it takes a slot and is counted) and can never be reached again;
//! * a negative mode is refused: Zig converts it to an unsigned byte, which stops the host process in ReleaseSafe;
//! * a step that would take a value past the range of a 64-bit integer is refused, and the sequence is left as it
//!   was; in Zig the overflow stops the host process (the iteration already counted);
//! * the counter fill's count is a whole number (Zig truncates 2.5 to 2 items) and at most 2^32 - 1, the most items a
//!   Haro list holds; a value past a 64-bit integer is refused there too.

use std::sync::{Mutex, MutexGuard};

const MAX_SEQUENCES: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Step,
    Repeat,
    Bounce,
}

struct Sequence {
    name: Vec<u8>,
    start: i64,
    step: i64,
    current: i64,
    min: i64,
    max: i64,
    mode: Mode,
    direction: i64,
    iteration: u64,
}

struct Table {
    slots: [Option<Sequence>; MAX_SEQUENCES],
    count: usize,
}

static TABLE: Mutex<Table> = Mutex::new(Table { slots: [const { None }; MAX_SEQUENCES], count: 0 });

fn table() -> MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(|p| p.into_inner())
}

impl Table {
    /// The first active sequence named `name`.
    fn find(&mut self, name: &[u8]) -> Option<&mut Sequence> {
        self.slots.iter_mut().flatten().find(|s| s.name == name)
    }
}

/// A sequence named `name`, from `start`, by `step`, in `mode` (0 step, 1 repeat, 2 or more bounce): the slot it
/// took, or -1 when all 32 are taken.
pub fn create(name: &[u8], start: i64, step: i64, mode: i32) -> Result<i32, String> {
    if mode < 0 {
        return Err(format!("mode {mode} is no mode: 0 steps, 1 repeats between the bounds, 2 bounces between them"));
    }
    let mode = match mode {
        0 => Mode::Step,
        1 => Mode::Repeat,
        _ => Mode::Bounce,
    };
    let mut t = table();
    let Some(idx) = t.slots.iter().position(Option::is_none) else {
        return Ok(-1);
    };
    t.slots[idx] = Some(Sequence {
        name: name.to_vec(),
        start,
        step,
        current: start,
        min: i64::MIN,
        max: i64::MAX,
        mode,
        direction: 1,
        iteration: 0,
    });
    t.count += 1;
    Ok(i32::try_from(idx).unwrap_or(-1))
}

/// The bounds a repeating or bouncing sequence keeps between: 1, or 0 for a name nobody created.
pub fn set_bounds(name: &[u8], min: i64, max: i64) -> i32 {
    let mut t = table();
    match t.find(name) {
        Some(s) => {
            s.min = min;
            s.max = max;
            1
        }
        None => 0,
    }
}

/// The sequence's current value, then a step on: Zig's stz_seq_next.
pub fn next(name: &[u8]) -> Result<i64, String> {
    let mut t = table();
    let Some(s) = t.find(name) else {
        return Ok(0);
    };
    let val = s.current;
    let past = || String::from("the next value passes the range of a 64-bit integer");
    let (current, direction) = match s.mode {
        Mode::Step => (s.current.checked_add(s.step).ok_or_else(past)?, s.direction),
        Mode::Repeat => {
            let c = s.current.checked_add(s.step).ok_or_else(past)?;
            if c > s.max {
                (s.min, s.direction)
            } else if c < s.min {
                (s.max, s.direction)
            } else {
                (c, s.direction)
            }
        }
        Mode::Bounce => {
            let by = s.step.checked_mul(s.direction).ok_or_else(past)?;
            let c = s.current.checked_add(by).ok_or_else(past)?;
            if c >= s.max {
                (s.max, -1)
            } else if c <= s.min {
                (s.min, 1)
            } else {
                (c, s.direction)
            }
        }
    };
    let iteration = s.iteration.checked_add(1).ok_or_else(|| String::from("the iteration count is full"))?;
    s.current = current;
    s.direction = direction;
    s.iteration = iteration;
    Ok(val)
}

pub fn current(name: &[u8]) -> i64 {
    table().find(name).map_or(0, |s| s.current)
}

pub fn iteration(name: &[u8]) -> u64 {
    table().find(name).map_or(0, |s| s.iteration)
}

/// Back to the start, the direction forward, the iteration 0; the bridge answers 1 whether or not the name was found.
pub fn reset(name: &[u8]) -> i32 {
    if let Some(s) = table().find(name) {
        s.current = s.start;
        s.direction = 1;
        s.iteration = 0;
    }
    1
}

pub fn count() -> i32 {
    i32::try_from(table().count).unwrap_or(i32::MAX)
}

/// The first sequence of that name is removed; the bridge answers 1 whether or not it was found.
pub fn destroy(name: &[u8]) -> i32 {
    let mut t = table();
    if let Some(idx) = t.slots.iter().position(|s| s.as_ref().is_some_and(|s| s.name == name)) {
        t.slots[idx] = None;
        t.count -= 1;
    }
    1
}

pub fn clear() {
    let mut t = table();
    for s in &mut t.slots {
        *s = None;
    }
    t.count = 0;
}

/// The counter fill of ring_bridge_sequence.zig: `n_items` values from `start` by `step`, reset to `restart` --
/// mode 1, "when you reach": when the loop index plus `start`, or the running value, equals `cycle` (0: never);
/// mode 2, "after you skip": every `cycle + 1` items, and when the running value equals `cycle + 1`. Any other mode,
/// and a count below 1, answer no item.
pub fn counter_fill(start: i64, step: i64, cycle: i64, restart: i64, n_items: i64, mode: i32) -> Result<Vec<i64>, String> {
    let past = || String::from("a value passes the range of a 64-bit integer");
    if n_items < 1 {
        return Ok(Vec::new());
    }
    if n_items > i64::from(u32::MAX) {
        return Err(format!("{n_items} items are more than a list holds (4294967295)"));
    }
    let mut out = Vec::new();
    let mut n = start;
    if mode == 1 {
        for idx in 0..n_items {
            if cycle != 0 && idx.checked_add(start).ok_or_else(past)? == cycle {
                n = restart;
            }
            out.push(n);
            n = n.checked_add(step).ok_or_else(past)?;
            if cycle != 0 && n == cycle {
                n = restart;
            }
        }
    } else if mode == 2 {
        let cycle_len = cycle.checked_add(1).ok_or_else(past)?;
        for idx in 0..n_items {
            if cycle_len > 0 && idx.checked_add(start).ok_or_else(past)? % cycle_len == 0 {
                n = restart;
            }
            out.push(n);
            n = n.checked_add(step).ok_or_else(past)?;
            if cycle_len > 0 && n == cycle_len {
                n = restart;
            }
        }
    }
    Ok(out)
}

/// The double nearest an i64, as Zig's @floatFromInt gives it: the high half times 2^32 is exact, and the one
/// addition rounds once, to nearest.
pub fn to_f64(n: i64) -> f64 {
    let hi = i32::try_from(n >> 32).unwrap_or(0);
    let lo = u32::try_from(n & 0xFFFF_FFFF).unwrap_or(0);
    f64::from(hi) * 4_294_967_296.0 + f64::from(lo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_repeats_and_bounces_as_zig_does() {
        clear();
        assert_eq!(create(b"b3", 0, 3, 2), Ok(0));
        assert_eq!(set_bounds(b"b3", 0, 7), 1);
        let got: Vec<i64> = (0..7).map(|_| next(b"b3").unwrap()).collect();
        assert_eq!(got, vec![0, 3, 6, 7, 4, 1, 0]);
        assert_eq!(create(b"rd", 2, -1, 1), Ok(1));
        set_bounds(b"rd", 0, 2);
        let got: Vec<i64> = (0..4).map(|_| next(b"rd").unwrap()).collect();
        assert_eq!(got, vec![2, 1, 0, 2]);
        assert!(create(b"neg", 0, 1, -1).is_err());
        assert_eq!(create(b"big", i64::MAX, 1, 0), Ok(2));
        assert!(next(b"big").is_err());
        assert_eq!(current(b"big"), i64::MAX);
        assert_eq!(iteration(b"big"), 0);
        clear();
        assert_eq!(count(), 0);
    }

    #[test]
    fn fills_counters_and_converts_as_zig_does() {
        assert_eq!(counter_fill(1, 1, 4, 1, 6, 1), Ok(vec![1, 2, 3, 1, 2, 3]));
        assert_eq!(counter_fill(0, 1, 2, 0, 7, 2), Ok(vec![0, 1, 2, 0, 1, 2, 0]));
        assert_eq!(counter_fill(0, 1, 0, 0, 0, 1), Ok(vec![]));
        assert_eq!(counter_fill(0, 1, 0, 0, 3, 0), Ok(vec![]));
        assert!(counter_fill(i64::MAX, 1, 0, 0, 2, 1).is_err());
        for n in [0, 1, -1, 5, 1 << 40, (1 << 53) + 1, i64::MAX, i64::MIN, -((1 << 53) + 3)] {
            #[allow(clippy::cast_precision_loss)]
            let want = n as f64;
            assert_eq!(to_f64(n), want);
        }
    }
}
