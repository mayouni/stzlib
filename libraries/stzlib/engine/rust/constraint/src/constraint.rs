//! Declarative validation: up to 128 named constraints in one table of the process, a check of a value against one of
//! them, and the message of the last check that failed.
//!
//! Ported from `engine/src/constraint.zig` (stzlib 9f08c4dec) function for function, with its bridge
//! `ring_bridge_constraint.zig`. A check answers 1 when the value passes, 0 when it fails -- and the constraint's
//! message becomes the last violation -- and -1 when the index names no constraint of that kind. A length check takes
//! the length, as the Zig bridge does.
//!
//! Three differences from the Zig, each a divergence in the batch's report:
//!
//! * a name is kept whole. constraint.zig copies at most 64 bytes of it into a fixed buffer, so a longer name came
//!   back cut, possibly inside a UTF-8 character;
//! * a negative index answers as an index past the table does: -1 for a check, an empty text for a name.
//!   constraint.zig converts it to `usize` with `@intCast`, which stops the host process (ReleaseSafe);
//! * a negative length bound is compared as the number it is: every length passes a minimum below 0, and none passes a
//!   maximum below 0. constraint.zig converts the bound to `usize` at the check, which stops the host process.
//!
//! The Zig's process-wide table (`var` at file level) is a static `Mutex`, taken back when poisoned.

use std::sync::{Mutex, MutexGuard};

const MAX_CONSTRAINTS: usize = 128;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Range,
    NotEmpty,
    MinLen,
    MaxLen,
}

struct Constraint {
    kind: Kind,
    name: Vec<u8>,
    msg: &'static [u8],
    min_val: f64,
    max_val: f64,
    int_param: i32,
}

struct Table {
    constraints: Vec<Constraint>,
    /// the message of the last check that failed; empty after clear
    violation: &'static [u8],
}

static TABLE: Mutex<Table> = Mutex::new(Table { constraints: Vec::new(), violation: b"" });

fn table() -> MutexGuard<'static, Table> {
    // Nothing here panics while the table is held; were it to, the table is whole between two statements, so it is
    // taken back rather than refused for good.
    TABLE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The new constraint's index, or -1 when the table holds 128.
fn add(c: Constraint) -> i32 {
    let mut t = table();
    if t.constraints.len() >= MAX_CONSTRAINTS {
        return -1;
    }
    t.constraints.push(c);
    // the index is below MAX_CONSTRAINTS (128), so it always fits
    i32::try_from(t.constraints.len() - 1).unwrap_or(-1)
}

pub fn add_range(name: &[u8], min_val: f64, max_val: f64) -> i32 {
    add(Constraint { kind: Kind::Range, name: name.to_vec(), msg: b"value out of range", min_val, max_val, int_param: 0 })
}

pub fn add_not_empty(name: &[u8]) -> i32 {
    add(Constraint {
        kind: Kind::NotEmpty,
        name: name.to_vec(),
        msg: b"value must not be empty",
        min_val: 0.0,
        max_val: 0.0,
        int_param: 0,
    })
}

pub fn add_min_len(name: &[u8], min: i32) -> i32 {
    add(Constraint { kind: Kind::MinLen, name: name.to_vec(), msg: b"value too short", min_val: 0.0, max_val: 0.0, int_param: min })
}

pub fn add_max_len(name: &[u8], max: i32) -> i32 {
    add(Constraint { kind: Kind::MaxLen, name: name.to_vec(), msg: b"value too long", min_val: 0.0, max_val: 0.0, int_param: max })
}

/// One check: -1 when `idx` names no constraint of `kind` (a negative index included), 1 when `passes` says so, and
/// otherwise 0 with the constraint's message as the last violation.
fn check(idx: i32, kind: Kind, passes: impl FnOnce(&Constraint) -> bool) -> i32 {
    let mut t = table();
    let Ok(i) = usize::try_from(idx) else { return -1 };
    let msg = match t.constraints.get(i) {
        Some(c) if c.kind == kind => {
            if passes(c) {
                return 1;
            }
            c.msg
        }
        _ => return -1,
    };
    t.violation = msg;
    0
}

pub fn check_range(idx: i32, val: f64) -> i32 {
    check(idx, Kind::Range, |c| val >= c.min_val && val <= c.max_val)
}

pub fn check_not_empty(idx: i32, str_len: usize) -> i32 {
    check(idx, Kind::NotEmpty, |_| str_len > 0)
}

pub fn check_min_len(idx: i32, str_len: usize) -> i32 {
    // a minimum below 0 is passed by every length
    check(idx, Kind::MinLen, |c| usize::try_from(c.int_param).map_or(true, |min| str_len >= min))
}

pub fn check_max_len(idx: i32, str_len: usize) -> i32 {
    // a maximum below 0 is passed by no length
    check(idx, Kind::MaxLen, |c| usize::try_from(c.int_param).is_ok_and(|max| str_len <= max))
}

/// The message of the last check that failed, or an empty text.
pub fn last_violation() -> Vec<u8> {
    table().violation.to_vec()
}

/// The name of the constraint at `idx`, whole, or an empty text for an index outside the table.
pub fn name(idx: i32) -> Vec<u8> {
    let t = table();
    match usize::try_from(idx).ok().and_then(|i| t.constraints.get(i)) {
        Some(c) => c.name.clone(),
        None => Vec::new(),
    }
}

pub fn count() -> i32 {
    // at most MAX_CONSTRAINTS (128), so it always fits
    i32::try_from(table().constraints.len()).unwrap_or(i32::MAX)
}

pub fn clear() {
    let mut t = table();
    t.constraints.clear();
    t.violation = b"";
}

#[cfg(test)]
mod tests {
    use super::*;

    // The seven test blocks of constraint.zig. The table is one for the process, so they run as one test, in order.
    #[test]
    fn the_test_blocks_of_constraint_zig() {
        clear();
        let idx = add_range(b"age", 0.0, 120.0);
        assert!(idx >= 0);
        assert_eq!(check_range(idx, 25.0), 1);
        assert_eq!(check_range(idx, 150.0), 0);

        clear();
        let idx = add_not_empty(b"name");
        assert_eq!(check_not_empty(idx, 5), 1);
        assert_eq!(check_not_empty(idx, 0), 0);

        clear();
        let idx = add_min_len(b"password", 8);
        assert_eq!(check_min_len(idx, 10), 1);
        assert_eq!(check_min_len(idx, 5), 0);

        clear();
        let idx = add_max_len(b"username", 20);
        assert_eq!(check_max_len(idx, 15), 1);
        assert_eq!(check_max_len(idx, 25), 0);

        clear();
        let idx = add_range(b"score", 0.0, 100.0);
        assert_eq!(check_range(idx, 200.0), 0);
        assert_eq!(last_violation(), b"value out of range");

        clear();
        add_range(b"a", 0.0, 10.0);
        add_not_empty(b"b");
        assert_eq!(count(), 2);
        clear();
        assert_eq!(count(), 0);

        clear();
        add_range(b"temperature", -40.0, 60.0);
        assert_eq!(name(0), b"temperature");

        // and the divergences
        clear();
        let long = [b'x'; 70];
        assert_eq!(add_not_empty(&long), 0);
        assert_eq!(name(0), long.to_vec());
        assert_eq!(check_not_empty(-1, 0), -1);
        assert!(name(-1).is_empty());
        let mn = add_min_len(b"p", -1);
        assert_eq!(check_min_len(mn, 0), 1);
        let mx = add_max_len(b"p", -1);
        assert_eq!(check_max_len(mx, 0), 0);
        assert_eq!(last_violation(), b"value too long");
        clear();
    }
}
