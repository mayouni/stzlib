//! The relations group: one process-wide table of 256 weighted triples -- a subject, a type of relation, an object --
//! read and removed by their position.
//!
//! Ported from `engine/src/relations.zig` at stzlib 9f08c4dec, function for function, with the same answers. The Zig
//! file-level `var`s (the table and its count) are one `State` behind a static `Mutex`. Carried differently, and
//! recorded as divergences:
//!
//! * a subject, type or object is kept whole; relations.zig keeps the first 64 bytes of each (MAX_STR), so a longer
//!   text read back was cut;
//! * `subject`, `object` and `rel_type` answer the bytes themselves; the Zig functions copy them into the bridge's
//!   64-byte buffer and answer their length, and the bridge answers an empty text for a length of 0;
//! * the weight is a finite number (the seam refuses NaN and the infinities, which mean no strength); Zig stores any
//!   double.
//!
//! `stz_rel_find_by_subject` and `stz_rel_find_by_object` are C exports of the Zig file that its bridge does not
//! register, so no Haro program reaches them; they are not carried.

use std::sync::{Mutex, MutexGuard};

const MAX_RELATIONS: usize = 256;

struct Relation {
    subject: Vec<u8>,
    rel_type: Vec<u8>,
    object: Vec<u8>,
    weight: f64,
    active: bool,
}

const NO_RELATION: Relation =
    Relation { subject: Vec::new(), rel_type: Vec::new(), object: Vec::new(), weight: 1.0, active: false };

struct State {
    relations: [Relation; MAX_RELATIONS],
    count: usize,
}

static STATE: Mutex<State> = Mutex::new(State { relations: [NO_RELATION; MAX_RELATIONS], count: 0 });

fn lock() -> MutexGuard<'static, State> {
    // no step below panics with the state half changed, so a poisoned lock is taken back
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A position or a count as the i32 the Zig functions answer; past i32 it panics, as Zig's @intCast stops.
fn as_i32(x: usize) -> i32 {
    i32::try_from(x).unwrap_or_else(|_| panic!("a value past the largest i32"))
}

/// The relation at a position, when the position is inside the table and holds one.
fn at(s: &State, idx: i32) -> Option<&Relation> {
    let ii = usize::try_from(idx).ok().filter(|i| *i < MAX_RELATIONS)?;
    let r = &s.relations[ii];
    if r.active { Some(r) } else { None }
}

/// Puts the triple in the first free position and answers it, or -1 when the table is full.
pub fn add(subject: &[u8], rel_type: &[u8], object: &[u8], weight: f64) -> i32 {
    let mut s = lock();
    let Some(idx) = s.relations.iter().position(|r| !r.active) else {
        return -1;
    };
    let r = &mut s.relations[idx];
    r.subject.clear();
    r.subject.extend_from_slice(subject);
    r.rel_type.clear();
    r.rel_type.extend_from_slice(rel_type);
    r.object.clear();
    r.object.extend_from_slice(object);
    r.weight = weight;
    r.active = true;
    s.count += 1;
    as_i32(idx)
}

pub fn count() -> i32 {
    as_i32(lock().count)
}

/// The subject at a position; an empty text where the position holds nothing.
pub fn subject(idx: i32) -> Vec<u8> {
    at(&lock(), idx).map(|r| r.subject.clone()).unwrap_or_default()
}

/// The object at a position; an empty text where the position holds nothing.
pub fn object(idx: i32) -> Vec<u8> {
    at(&lock(), idx).map(|r| r.object.clone()).unwrap_or_default()
}

/// The type of relation at a position; an empty text where the position holds nothing.
pub fn rel_type(idx: i32) -> Vec<u8> {
    at(&lock(), idx).map(|r| r.rel_type.clone()).unwrap_or_default()
}

/// The weight at a position; 0 where the position holds nothing.
pub fn weight(idx: i32) -> f64 {
    at(&lock(), idx).map(|r| r.weight).unwrap_or(0.0)
}

/// Removes the relation at a position, if one is there; no other position moves. Answers 1 always, as the Zig bridge.
pub fn remove(idx: i32) -> i32 {
    let mut s = lock();
    if let Some(ii) = usize::try_from(idx).ok().filter(|i| *i < MAX_RELATIONS)
        && s.relations[ii].active
    {
        s.relations[ii].active = false;
        s.count -= 1;
    }
    1
}

pub fn clear() {
    let mut s = lock();
    for r in s.relations.iter_mut() {
        r.active = false;
    }
    s.count = 0;
}
