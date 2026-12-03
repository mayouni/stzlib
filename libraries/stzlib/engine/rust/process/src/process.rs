//! The process's own facts: its id, how long it has run (on a monotonic clock, from the library's load), and the
//! machine it was built for.
//!
//! Ported from `engine/src/process.zig` at stzlib 9f08c4dec. The baseline of the uptime, Zig's file-level `g_start`, is
//! a static `Mutex`, set by `init` when Haro loads the library (`rpp_init`, as the Zig bridge's registerAll calls
//! process_init) and on first use otherwise. Zig's `std.time.Instant` and Rust's `Instant` are both the system's
//! monotonic counter; Zig answers 0 when the clock cannot be read, which Rust's cannot fail to be.

use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

static START: Mutex<Option<Instant>> = Mutex::new(None);

fn start() -> MutexGuard<'static, Option<Instant>> {
    START.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Captures the baseline the uptime counts from (Zig's process_init, called when the library is loaded).
pub fn init() {
    *start() = Some(Instant::now());
}

/// Nanoseconds since the baseline, which is taken now when nothing set it (Zig's `now.since(start)`, a u64).
fn uptime_nanos() -> u64 {
    let base = *start().get_or_insert_with(Instant::now);
    u64::try_from(Instant::now().duration_since(base).as_nanos()).unwrap_or_else(|_| panic!("an uptime past 2^64 ns"))
}

/// @floatFromInt: the nearest double, which is what `as f64` gives a u64 (exact below 2^53 ns, about 104 days).
fn to_f64(x: u64) -> f64 {
    x as f64
}

pub fn pid() -> i64 {
    i64::from(std::process::id())
}

pub fn uptime_ns() -> f64 {
    to_f64(uptime_nanos())
}

pub fn uptime_ms() -> f64 {
    to_f64(uptime_nanos()) / 1_000_000.0
}

pub fn uptime_s() -> f64 {
    to_f64(uptime_nanos()) / 1_000_000_000.0
}

/// The processor the library was built for, in Zig's word for it (`@tagName(builtin.cpu.arch)`): x86_64, aarch64.
pub fn arch() -> Vec<u8> {
    std::env::consts::ARCH.as_bytes().to_vec()
}

/// The operating system the library was built for, in Zig's word for it (`@tagName(builtin.os.tag)`): windows, linux.
pub fn os() -> Vec<u8> {
    std::env::consts::OS.as_bytes().to_vec()
}

/// 0 little-endian, 1 big-endian.
pub fn endian() -> i32 {
    if cfg!(target_endian = "little") { 0 } else { 1 }
}

pub fn ptr_size() -> i32 {
    i32::try_from(std::mem::size_of::<usize>()).unwrap_or(i32::MAX)
}
