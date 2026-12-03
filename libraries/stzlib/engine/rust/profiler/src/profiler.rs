//! A simple profiler: named timers with call counts, in one table for the process. Ported from
//! `engine/src/profiler.zig` at stzlib 9f08c4dec, function by function, with the bridge's conversions
//! (`ring_bridge_profiler.zig`).
//!
//! As in Zig, the table holds 128 timers and a name of at most 64 bytes, and the codes are Zig's: begin answers 0, -1
//! for a name over 64 bytes, -2 when no timer is free, -3 when the timer already runs; end answers 0, -1 for an
//! unknown name, -2 when the timer does not run.
//!
//! Differences from the Zig column, recorded in the batch report:
//! * spans are measured on the monotonic clock (`Instant`), where profiler.zig reads the wall clock
//!   (`std.time.nanoTimestamp`), which a change of the system's time moves -- a span measured across one can come out
//!   negative or hours long;
//! * a timer made in a free place starts stopped: profiler.zig's clear leaves each place's running flag as it was, so
//!   a timer made where a running one was cleared answers -3 to its first begin, and its first end measures from the
//!   cleared timer's start.

use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MAX_TIMERS: usize = 128;
const MAX_NAME: usize = 64;

#[derive(Clone, Copy)]
struct Timer {
    name: [u8; MAX_NAME],
    name_len: usize,
    total_ns: i128,
    start_ns: i128,
    calls: u64,
    running: bool,
    active: bool,
}

const UNUSED: Timer =
    Timer { name: [0; MAX_NAME], name_len: 0, total_ns: 0, start_ns: 0, calls: 0, running: false, active: false };

/// profiler.zig's file-level `timers`.
static TIMERS: Mutex<[Timer; MAX_TIMERS]> = Mutex::new([UNUSED; MAX_TIMERS]);

/// The instant the process's first reading was taken; every reading is the nanoseconds since it.
static ORIGIN: OnceLock<Instant> = OnceLock::new();

fn table() -> std::sync::MutexGuard<'static, [Timer; MAX_TIMERS]> {
    TIMERS.lock().unwrap_or_else(|p| p.into_inner())
}

fn now() -> i128 {
    let origin = ORIGIN.get_or_init(Instant::now);
    // nanoseconds since the origin: below 2^94, inside i128
    i128::try_from(origin.elapsed().as_nanos()).unwrap_or(i128::MAX)
}

fn find_timer(t: &[Timer; MAX_TIMERS], name: &[u8]) -> Option<usize> {
    t.iter().position(|x| x.active && x.name_len == name.len() && &x.name[..x.name_len] == name)
}

fn find_free(t: &[Timer; MAX_TIMERS]) -> Option<usize> {
    t.iter().position(|x| !x.active)
}

/// The value as the double the bridge answers: exact below 2^53, rounded to the nearest above, as Zig's
/// `@floatFromInt`.
fn to_f64(x: i128) -> f64 {
    x as f64
}

pub fn begin(name: &[u8]) -> i32 {
    if name.len() > MAX_NAME {
        return -1;
    }
    let mut t = table();
    let i = match find_timer(&t, name) {
        Some(i) => i,
        None => {
            let Some(i) = find_free(&t) else { return -2 };
            t[i].name[..name.len()].copy_from_slice(name);
            t[i].name_len = name.len();
            t[i].total_ns = 0;
            t[i].calls = 0;
            t[i].active = true;
            // a new timer starts stopped, whatever the place held before (profiler.zig leaves the old flag)
            t[i].running = false;
            i
        }
    };
    if t[i].running {
        return -3;
    }
    t[i].start_ns = now();
    t[i].running = true;
    0
}

pub fn end(name: &[u8]) -> i32 {
    let mut t = table();
    if let Some(i) = find_timer(&t, name) {
        if !t[i].running {
            return -2;
        }
        t[i].total_ns += now() - t[i].start_ns;
        t[i].calls += 1;
        t[i].running = false;
        return 0;
    }
    -1
}

pub fn total_ns(name: &[u8]) -> f64 {
    let t = table();
    match find_timer(&t, name) {
        Some(i) => to_f64(t[i].total_ns),
        None => -1.0,
    }
}

pub fn total_ms(name: &[u8]) -> f64 {
    let ns = total_ns(name);
    if ns < 0.0 {
        return -1.0;
    }
    ns / 1_000_000.0
}

pub fn calls(name: &[u8]) -> u64 {
    let t = table();
    match find_timer(&t, name) {
        Some(i) => t[i].calls,
        None => 0,
    }
}

pub fn avg_ns(name: &[u8]) -> f64 {
    let t = table();
    match find_timer(&t, name) {
        Some(i) => {
            if t[i].calls == 0 {
                return 0.0;
            }
            // exact below 2^53, as Zig's @floatFromInt
            to_f64(t[i].total_ns) / (t[i].calls as f64)
        }
        None => -1.0,
    }
}

pub fn reset(name: &[u8]) -> i32 {
    let mut t = table();
    if let Some(i) = find_timer(&t, name) {
        t[i].total_ns = 0;
        t[i].calls = 0;
        t[i].running = false;
        return 0;
    }
    -1
}

pub fn clear() {
    let mut t = table();
    for x in t.iter_mut() {
        x.active = false;
    }
}

pub fn count() -> u32 {
    let t = table();
    let mut n: u32 = 0;
    for x in t.iter() {
        if x.active {
            n += 1;
        }
    }
    n
}
