//! The timeline group: one store of 256 events for the process, each a label and an i64 timestamp (epoch ms, or any
//! unit the caller chooses). Ported from engine/src/timeline.zig (stzlib 9f08c4dec) function for function, with the
//! bridge's answers of ring_bridge_timeline.zig.
//!
//! The Zig file's `var` store becomes one `static` `Mutex`, taken back when poisoned. Two differences, each recorded in
//! the group's report:
//!
//! * a label is kept whole. Zig keeps its first 128 bytes;
//! * a duration past the largest i64 is refused. Zig computes `b - a` and then `-diff` in i64, and an overflow in
//!   either stops the host; here the same two steps are checked, in the same order, on the same inputs.
//!
//! events_between and events_sorted fill a list of slots in Zig, which the bridge drops and answers only its length;
//! the list is built here too, the same way, and its length answered.

use std::sync::{Mutex, MutexGuard};

const MAX_EVENTS: usize = 256;

struct Event {
    label: Vec<u8>,
    timestamp: i64,
    active: bool,
}

const EMPTY_EVENT: Event = Event { label: Vec::new(), timestamp: 0, active: false };

struct Store {
    events: [Event; MAX_EVENTS],
    event_count: usize,
}

static STORE: Mutex<Store> = Mutex::new(Store { events: [EMPTY_EVENT; MAX_EVENTS], event_count: 0 });

fn store() -> MutexGuard<'static, Store> {
    // No step below panics while the store is held; were one to, it is as far as it got, and is taken back rather
    // than refused for good.
    STORE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A slot or a count of the store, as the i32 Zig answers with `@intCast`: none passes 256.
fn small(i: usize) -> i32 {
    i32::try_from(i).expect("a slot or a count of the store is at most 256")
}

/// Zig's `if (idx < 0 or idx >= MAX_EVENTS) ...; const i: usize = @intCast(idx);`.
fn index(idx: i32) -> Option<usize> {
    usize::try_from(idx).ok().filter(|&i| i < MAX_EVENTS)
}

/// The active event at slot `idx`, if any.
fn live(s: &Store, idx: i32) -> Option<&Event> {
    let i = index(idx)?;
    let e = &s.events[i];
    if e.active { Some(e) } else { None }
}

/// Adds an event in the first free slot and answers the slot, or -1 when the store is full.
pub fn add_event(label: &[u8], timestamp: i64) -> i32 {
    let mut s = store();
    let Some(slot) = (0..MAX_EVENTS).find(|&i| !s.events[i].active) else { return -1 };
    let e = &mut s.events[slot];
    e.label = label.to_vec();
    e.timestamp = timestamp;
    e.active = true;
    s.event_count += 1;
    small(slot)
}

pub fn event_count() -> i32 {
    small(store().event_count)
}

/// The label of the event at slot `idx`; empty for no event. The Zig bridge answers the same through a 128-byte buffer.
pub fn event_label(idx: i32) -> Vec<u8> {
    let s = store();
    live(&s, idx).map(|e| e.label.clone()).unwrap_or_default()
}

pub fn event_time(idx: i32) -> i64 {
    let s = store();
    live(&s, idx).map_or(0, |e| e.timestamp)
}

/// Zig's `stz_tl_events_between`: the slots of the events from the lower to the higher end, both included.
fn between(s: &Store, t1: i64, t2: i64) -> Vec<usize> {
    let lo = t1.min(t2);
    let hi = t1.max(t2);
    (0..MAX_EVENTS).filter(|&i| s.events[i].active && s.events[i].timestamp >= lo && s.events[i].timestamp <= hi).collect()
}

/// How many events fall from the lower of t1 and t2 to the higher, both included.
pub fn events_between(t1: i64, t2: i64) -> i32 {
    small(between(&store(), t1, t2).len())
}

/// Zig's `stz_tl_events_sorted`: the slots of the events, by timestamp, by insertion sort (stable: equal times keep
/// the order of their slots).
fn sorted(s: &Store) -> Vec<usize> {
    let mut indices: Vec<usize> = (0..MAX_EVENTS).filter(|&i| s.events[i].active).collect();
    for j in 1..indices.len() {
        let key = indices[j];
        let mut k = j;
        while k > 0 && s.events[indices[k - 1]].timestamp > s.events[key].timestamp {
            indices[k] = indices[k - 1];
            k -= 1;
        }
        indices[k] = key;
    }
    indices
}

/// How many events the store holds, counted by sorting them; no event moves.
pub fn events_sorted() -> i32 {
    small(sorted(&store()).len())
}

/// The absolute difference of the times of the events at slots idx1 and idx2; 0 when either holds no event. Refused
/// when the difference passes the largest i64.
pub fn duration(idx1: i32, idx2: i32) -> Result<i64, String> {
    let s = store();
    let (Some(a), Some(b)) = (live(&s, idx1), live(&s, idx2)) else { return Ok(0) };
    let too_far = || format!("the duration from {} to {} passes the largest 64-bit integer", a.timestamp, b.timestamp);
    let diff = b.timestamp.checked_sub(a.timestamp).ok_or_else(too_far)?;
    if diff < 0 { diff.checked_neg().ok_or_else(too_far) } else { Ok(diff) }
}

/// Removes the event at slot `idx`, when there is one.
pub fn remove(idx: i32) {
    let mut s = store();
    let Some(i) = index(idx) else { return };
    if s.events[i].active {
        s.events[i].active = false;
        s.event_count -= 1;
    }
}

pub fn clear() {
    let mut s = store();
    for e in s.events.iter_mut() {
        e.active = false;
    }
    s.event_count = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    // The store is the process's, so the Zig test blocks run as one test, in order.
    #[test]
    fn the_zig_test_blocks() {
        clear();
        assert!(add_event(b"start", 1000) >= 0);
        assert!(add_event(b"middle", 2000) >= 0);
        assert!(add_event(b"end", 3000) >= 0);
        assert_eq!(event_count(), 3);
        clear();

        let idx = add_event(b"hello", 100);
        assert_eq!(event_label(idx), b"hello");
        clear();

        let idx = add_event(b"ts", 42000);
        assert_eq!(event_time(idx), 42000);
        clear();

        for (l, t) in [(b"a", 100), (b"b", 200), (b"c", 300), (b"d", 400)] {
            add_event(l, t);
        }
        assert_eq!(events_between(150, 350), 2);
        clear();

        add_event(b"c", 300);
        add_event(b"a", 100);
        add_event(b"b", 200);
        let order = sorted(&store());
        assert_eq!(order.len(), 3);
        assert_eq!(event_time(small(order[0])), 100);
        assert_eq!(event_time(small(order[1])), 200);
        assert_eq!(event_time(small(order[2])), 300);
        clear();

        let a = add_event(b"x", 1000);
        let b = add_event(b"y", 3500);
        assert_eq!(duration(a, b), Ok(2500));
        remove(a);
        assert_eq!(event_count(), 1);
        clear();

        add_event(b"a", i64::MIN);
        add_event(b"b", i64::MAX);
        assert!(duration(0, 1).is_err());
        clear();
        add_event(b"a", 0);
        add_event(b"b", i64::MIN);
        assert!(duration(0, 1).is_err());
        clear();
    }
}
