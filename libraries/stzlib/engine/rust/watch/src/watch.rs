//! The watch group: 64 stopwatches of nanosecond precision and a timestamp, both on a monotonic clock counted from the
//! library's load.
//!
//! Ported from `engine/src/watch.zig` at stzlib 9f08c4dec, function for function, with the same arithmetic in the
//! same order. The Zig file-level `var`s (the three arrays of 64) are one `State` behind a static `Mutex`; the baseline
//! instant, `g_base`, is its own `Mutex`, set by `init` when Haro loads the library (`rpp_init`, as the Zig bridge's
//! registerAll calls watch_init) and on first use otherwise. Zig's `std.time.Instant` and Rust's `Instant` are both the
//! system's monotonic counter (QueryPerformanceCounter on Windows); Zig's `now()` answers 0 when the clock cannot be
//! read, which Rust's `Instant::now` cannot fail to do.

use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

const WATCHES: usize = 64;

struct State {
    watches: [i128; WATCHES],
    running: [bool; WATCHES],
    elapsed: [i128; WATCHES],
}

static STATE: Mutex<State> = Mutex::new(State { watches: [0; WATCHES], running: [false; WATCHES], elapsed: [0; WATCHES] });

static BASE: Mutex<Option<Instant>> = Mutex::new(None);

fn lock() -> MutexGuard<'static, State> {
    // the state is plain numbers, whole after any panic, so a poisoned lock is taken back
    STATE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn base() -> MutexGuard<'static, Option<Instant>> {
    BASE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Captures the baseline the timestamps count from (Zig's watch_init, called when the library is loaded).
pub fn init() {
    *base() = Some(Instant::now());
}

/// Nanoseconds since the baseline, which is taken now when nothing set it.
fn now() -> i128 {
    let b = *base().get_or_insert_with(Instant::now);
    let t = Instant::now();
    // Zig's Instant.since answers a u64 of nanoseconds (584 years); the conversion to i128 widens
    let ns = u64::try_from(t.duration_since(b).as_nanos()).unwrap_or_else(|_| panic!("a duration past 2^64 ns"));
    i128::from(ns)
}

/// The watch an id names, or None for an id past the last (the Zig functions' `id >= 64` answer).
fn slot(id: u32) -> Option<usize> {
    usize::try_from(id).ok().filter(|i| *i < WATCHES)
}

/// @floatFromInt: the nearest double, which is what `as f64` gives an i128 (exact below 2^53 ns, about 104 days).
fn to_f64(x: i128) -> f64 {
    x as f64
}

pub fn start(id: u32) -> i32 {
    let Some(i) = slot(id) else {
        return -1;
    };
    let mut s = lock();
    s.watches[i] = now();
    s.running[i] = true;
    s.elapsed[i] = 0;
    0
}

pub fn stop(id: u32) -> i32 {
    let Some(i) = slot(id) else {
        return -1;
    };
    let mut s = lock();
    if !s.running[i] {
        return -2;
    }
    let run = now() - s.watches[i];
    s.elapsed[i] += run;
    s.running[i] = false;
    0
}

pub fn resume(id: u32) -> i32 {
    let Some(i) = slot(id) else {
        return -1;
    };
    let mut s = lock();
    if s.running[i] {
        return -2;
    }
    s.watches[i] = now();
    s.running[i] = true;
    0
}

pub fn reset(id: u32) -> i32 {
    let Some(i) = slot(id) else {
        return -1;
    };
    let mut s = lock();
    s.watches[i] = 0;
    s.running[i] = false;
    s.elapsed[i] = 0;
    0
}

pub fn elapsed_ns(id: u32) -> f64 {
    let Some(i) = slot(id) else {
        return -1.0;
    };
    let s = lock();
    let mut total = s.elapsed[i];
    if s.running[i] {
        total += now() - s.watches[i];
    }
    to_f64(total)
}

pub fn elapsed_us(id: u32) -> f64 {
    elapsed_ns(id) / 1000.0
}

pub fn elapsed_ms(id: u32) -> f64 {
    elapsed_ns(id) / 1_000_000.0
}

pub fn elapsed_s(id: u32) -> f64 {
    elapsed_ns(id) / 1_000_000_000.0
}

pub fn is_running(id: u32) -> i32 {
    let Some(i) = slot(id) else {
        return -1;
    };
    i32::from(lock().running[i])
}

pub fn timestamp_ns() -> f64 {
    to_f64(now())
}

pub fn timestamp_ms() -> f64 {
    to_f64(now()) / 1_000_000.0
}
