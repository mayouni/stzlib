//! A cache of texts by key, for the whole process: 256 entries, a key of up to 128 bytes, a value of up to 4,096
//! bytes, each with a time to live in milliseconds (0: it never expires); `get` counts its hits and its misses.
//!
//! Ported from `engine/src/cache.zig` and `ring_bridge_cache.zig` at stzlib 9f08c4dec, function for function. The Zig
//! file-level `var slots`, `cache_hits` and `cache_misses` are one static `Mutex` here, taken back when poisoned. A
//! key or a value is a `Vec` no longer than Zig's fixed array, so every answer is the Zig one; `get` answers a value
//! whole, as the Zig bridge's 4,096-byte buffer always holds one. Two differences, neither an answer the guard sees:
//!
//! * an entry's age is read from the monotonic clock (`Instant`); Zig reads the wall clock (`nanoTimestamp`), so a
//!   change of the system's time could expire an entry early or keep it past its time;
//! * Zig keeps a count of hits per entry that nothing reads; it is not kept here.

use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

const MAX_SLOTS: usize = 256;
const MAX_KEY: usize = 128;
const MAX_VAL: usize = 4096;

struct Slot {
    key: Vec<u8>,
    val: Vec<u8>,
    active: bool,
    /// the time to live in nanoseconds, 0 for none (Zig's i128 `ttl_ns`)
    ttl_ns: i128,
    created: Option<Instant>,
}

impl Slot {
    const EMPTY: Slot = Slot { key: Vec::new(), val: Vec::new(), active: false, ttl_ns: 0, created: None };
}

struct Cache {
    slots: [Slot; MAX_SLOTS],
    hits: u64,
    misses: u64,
}

static CACHE: Mutex<Cache> = Mutex::new(Cache { slots: [const { Slot::EMPTY }; MAX_SLOTS], hits: 0, misses: 0 });

fn cache() -> MutexGuard<'static, Cache> {
    // the slots and counts are whole after any panic, so a poisoned lock is taken back
    CACHE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The live entry for `key`. An entry found past its time to live is dropped, and None answered.
fn find_slot(c: &mut Cache, key: &[u8]) -> Option<usize> {
    for (i, s) in c.slots.iter_mut().enumerate() {
        if s.active && s.key == key {
            if s.ttl_ns > 0 {
                let age = s.created.map_or(0, |t| t.elapsed().as_nanos());
                let elapsed = i128::try_from(age).unwrap_or(i128::MAX);
                if elapsed > s.ttl_ns {
                    s.active = false;
                    return None;
                }
            }
            return Some(i);
        }
    }
    None
}

fn find_free_slot(c: &Cache) -> Option<usize> {
    c.slots.iter().position(|s| !s.active)
}

/// Keeps `val` under `key`: 0; -1 for a key past 128 bytes or a value past 4,096; -2 when all 256 entries are taken
/// and `key` is not one of them.
pub fn put(key: &[u8], val: &[u8], ttl_ms: u64) -> i32 {
    if key.len() > MAX_KEY || val.len() > MAX_VAL {
        return -1;
    }
    let mut c = cache();
    let Some(idx) = find_slot(&mut c, key).or_else(|| find_free_slot(&c)) else { return -2 };
    let s = &mut c.slots[idx];
    s.key.clear();
    s.key.extend_from_slice(key);
    s.val.clear();
    s.val.extend_from_slice(val);
    s.active = true;
    s.created = Some(Instant::now());
    s.ttl_ns = if ttl_ms > 0 { i128::from(ttl_ms) * 1_000_000 } else { 0 };
    0
}

/// The value kept under `key`, a hit; the empty text and a miss when there is none.
pub fn get(key: &[u8]) -> Vec<u8> {
    let mut c = cache();
    match find_slot(&mut c, key) {
        Some(idx) => {
            let v = c.slots[idx].val.clone();
            c.hits += 1;
            v
        }
        None => {
            c.misses += 1;
            Vec::new()
        }
    }
}

/// 1 when `key` has a live entry; counts neither a hit nor a miss.
pub fn has(key: &[u8]) -> i32 {
    let mut c = cache();
    if find_slot(&mut c, key).is_some() { 1 } else { 0 }
}

pub fn remove(key: &[u8]) -> i32 {
    let mut c = cache();
    match find_slot(&mut c, key) {
        Some(idx) => {
            c.slots[idx].active = false;
            0
        }
        None => -1,
    }
}

/// Drops every entry and sets both counts to 0.
pub fn clear() {
    let mut c = cache();
    for s in c.slots.iter_mut() {
        s.active = false;
    }
    c.hits = 0;
    c.misses = 0;
}

/// The entries kept, an expired one included until a lookup finds it.
pub fn size() -> u32 {
    let c = cache();
    let mut count: u32 = 0;
    for s in c.slots.iter() {
        if s.active {
            count += 1;
        }
    }
    count
}

pub fn hit_count() -> u64 {
    cache().hits
}

pub fn miss_count() -> u64 {
    cache().misses
}

/// hits / (hits + misses), 0 before any `get`.
pub fn hit_rate() -> f64 {
    let c = cache();
    let total = c.hits + c.misses;
    if total == 0 {
        return 0.0;
    }
    // Zig's @floatFromInt on each count: round to nearest, which `as f64` is
    (c.hits as f64) / (total as f64)
}
