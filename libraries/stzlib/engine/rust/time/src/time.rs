//! The engine's clock: the wall clock read in nanoseconds since 1970, and a blocking sleep. Ported from
//! `engine/src/time.zig` at stzlib 9f08c4dec, function by function, with the bridge's conversions
//! (`ring_bridge_time.zig`).
//!
//! time.zig's every reading is `std.time.nanoTimestamp()`, the WALL clock (GetSystemTimePreciseAsFileTime on Windows,
//! the realtime clock elsewhere), whatever its comments call it: now_ms is the same reading as wall_ms. Library code
//! (stzLog, telemetry) reads these numbers as absolute times, so the twin reads the same clock -- Rust's SystemTime,
//! the same system call on each platform -- and keeps time.zig's arithmetic: the milliseconds and microseconds are the
//! nanoseconds divided and rounded down.
//!
//! Differences from the Zig column, recorded in the batch report:
//! * a reading answers an integer, exactly; the Zig bridge answers a double, which keeps a nanosecond count of today
//!   to 256 ns (past 2^53) and which a .haro program cannot mix with an integer;
//! * sleep_ms of more than 18,446,744,073,709 ms (whose nanoseconds pass the largest u64) is refused, where the Zig
//!   multiplication overflows and stops the host.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Nanoseconds in a millisecond, as std.time.ns_per_ms.
const NS_PER_MS: u64 = 1_000_000;

/// The wall clock in nanoseconds since 1970-01-01T00:00:00Z, negative before it: std.time.nanoTimestamp().
fn nano_timestamp() -> i128 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        // a Duration's nanoseconds are below 2^94, inside i128 either way
        Ok(d) => i128::try_from(d.as_nanos()).unwrap_or(i128::MAX),
        Err(e) => -i128::try_from(e.duration().as_nanos()).unwrap_or(i128::MAX),
    }
}

/// A reading, as the i64 Haro holds; refused when the clock reads outside i64's range.
fn to_i64(x: i128, unit: &str) -> Result<i64, String> {
    i64::try_from(x).map_err(|_| format!("the clock reads {x} {unit}, outside the range of a 64-bit integer"))
}

/// The wall clock in milliseconds since 1970, rounded down: std.time.milliTimestamp().
pub fn now_ms() -> Result<i64, String> {
    to_i64(nano_timestamp().div_euclid(1_000_000), "ms")
}

/// The wall clock in microseconds since 1970, rounded down.
pub fn now_us() -> Result<i64, String> {
    to_i64(nano_timestamp().div_euclid(1_000), "us")
}

/// The wall clock in nanoseconds since 1970.
pub fn now_ns() -> Result<i64, String> {
    to_i64(nano_timestamp(), "ns")
}

/// The wall clock in milliseconds since 1970: the same reading as now_ms, under the name that says so.
pub fn wall_ms() -> Result<i64, String> {
    to_i64(nano_timestamp().div_euclid(1_000_000), "ms")
}

/// Blocks the calling thread for `ms` milliseconds. The milliseconds are turned into nanoseconds as time.zig turns
/// them, so an `ms` whose nanoseconds pass the largest u64 overflows -- a refusal at the seam.
pub fn sleep_ms(ms: u64) {
    let ns = ms * NS_PER_MS;
    std::thread::sleep(Duration::from_nanos(ns));
}

/// The resolution time.zig claims for its clock, in nanoseconds: 1.
pub fn resolution_ns() -> u64 {
    1
}
